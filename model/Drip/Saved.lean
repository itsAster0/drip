import Drip.Read
import Drip.World

/-! Reading what an older release saved, as `docs/saved.md` says and `live/shape.rs` in the engine does it.

The bytes say which shapes the old release had. `compare` finds out whether they fit those of this version, and which old shape is read as which new
one. Then `read` makes values and records of the bytes. **Whatever the bytes are, they only hold values of the types that this version says**
(`saved_good`), or nothing is read.

The engine also stops when too much is inside each other. Here that's `fuel`, and the proof holds for any. -/

namespace Drip.Saved

/-! ## Bytes -/

abbrev Bytes := List UInt8
abbrev Parse := StateT Bytes Option

def byte : Parse UInt8 := fun
  | [] => none
  | b :: rest => some (b, rest)

def some_ (count : Nat) : Parse Bytes := fun bytes =>
  let own := bytes.take count
  if own.length = count then some (own, bytes.drop count) else none

/-- The first byte is the smallest part. -/
def ofBytes (bytes : Bytes) : Nat := bytes.foldr (fun b n => n * 256 + b.toNat) 0

def number : Parse Nat := do return ofBytes (← some_ 4)

def eight : Parse UInt64 := do return (ofBytes (← some_ 8)).toUInt64

def name : Parse ByteArray := do return ⟨(← some_ (← number)).toArray⟩

def text : Parse String := do
  match String.fromUTF8? (← name) with
  | some text => return text
  | none => failure

def plain : UInt8 → Parse Value
  | 0 => return .int (← eight).toInt64
  | 1 => return .num (Float.ofBits (← eight))
  | 2 => return .bool ((← byte) == 1)
  | _ => return .text (← text)

def times [Monad M] (x : M α) : Nat → M (List α)
  | 0 => return []
  | n + 1 => do
    let one ← x
    return one :: (← times x n)

/-! ## Shapes of the file -/

/-- A shape as the file has it. The numbers are places among all of them. -/
inductive Old where
  | plain (kind : UInt8) (name : ByteArray)
  | list (item : Nat)
  | map (key value : Nat)
  | maybe (of : Nat)
  | record (name : ByteArray) (fields : List (ByteArray × Nat))
  | enum (name : ByteArray) (error : Bool) (cases : List (ByteArray × List Nat))

/-- The place of a shape has 16 bits. -/
def place : Parse Nat := do
  let n ← number
  if n < 65536 then return n else failure

def many (one : Parse α) : Parse (List α) := do times one (← number)

def Old.read : Parse Old := do
  match ← byte with
  | 0 => return .plain (← byte) (← name)
  | 1 => return .list (← place)
  | 2 => return .map (← place) (← place)
  | 3 => return .maybe (← place)
  | 4 => return .record (← name) (← many do return (← name, ← place))
  | 5 =>
    let error := (← byte) == 1
    return .enum (← name) error (← many do return (← name, ← many place))
  | _ => failure

def Old.inside : Old → List Nat
  | .plain .. => []
  | .list of | .maybe of => [of]
  | .map key of => [key, of]
  | .record _ fields => fields.map (·.2)
  | .enum _ _ cases => cases.flatMap (·.2)

/-- All shapes up to the end of the bytes -/
def olds : Nat → Bytes → Option (List Old)
  | _, [] => some []
  | 0, _ => none
  | fuel + 1, bytes => do
    let (one, rest) ← Old.read bytes
    return one :: (← olds fuel rest)

/-! ## Whether they fit -/

/-- Where the file has this field, by its name -/
def find (fields : List (ByteArray × Nat)) (field : Field) : Option Nat := fields.findIdx? (·.1 = field.name.toUTF8)

def kindTy : UInt8 → Ty
  | 0 => .int
  | 1 => .num
  | 2 => .bool
  | _ => .text

/-- Whether an old type can be this one, by what they are called. Without `names` that doesn't count for the types of the app, which have
a dot in their name. A value under a name from before is read like that. -/
def sameName (names : Bool) (old : ByteArray) (now : String) : Bool :=
  old = now.toUTF8 || (!names && old.data.contains 46 && now.toUTF8.data.contains 46)

/-- One value of an old shape can be read as one of the new shape, if that's also true for each of these. -/
def inside (m : Module) (names : Bool) (old : List Old) (o : Nat) (n : UInt16) : Option (List (Nat × UInt16)) :=
  match old[o]?, m.shapes[n.toNat]? with
  | some is, some shape => match is, shape.is with
    | .plain kind name, .plain now => if m.ty (shape.slots.getD 0 0) = some (kindTy kind) ∧ sameName names name now then some [] else none
    | .list a, .list b | .maybe a, .maybe b => some [(a, b)]
    | .map k a, .map k' b => some [(k, k'), (a, b)]
    | .record name fields, .record now new =>
      if sameName names name now ∧ new.toList.all (fun f => (find fields f).isSome || f.default.isSome) then
        some (new.toList.filterMap fun f => (find fields f).bind fun at_ => fields[at_]?.map (·.2, f.shape))
      else none
    | .enum name _ cases, .enum now _ new =>
      if sameName names name now ∧ cases.length = new.size ∧
        (cases.zip new.toList).all (fun (a, b) => a.1 = b.name.toUTF8 ∧ a.2.length = b.values.size) then
        some ((cases.zip new.toList).flatMap fun (a, b) => a.2.zip (b.values.toList.map (·.shape)))
      else none
    | _, _ => none
  | _, _ => none

/-- All pairs that these lead to, or nothing when some don't fit -/
def compare (m : Module) (names : Bool) (old : List Old) : Nat → List (Nat × UInt16) → List (Nat × UInt16) → Option (List (Nat × UInt16))
  | _, [], seen => some seen
  | 0, _, _ => none
  | fuel + 1, p :: left, seen =>
    if p ∈ seen then compare m names old fuel left seen
    else match inside m names old p.1 p.2 with
      | some more => compare m names old fuel (more ++ left) (p :: seen)
      | none => none

/-! ## Values -/

/-- What stays the same while a state is read -/
structure Reader where
  m : Module
  old : List Old
  /-- The entries by their numbers. 0 is the state itself, and the others are its records. -/
  entries : List (Nat × Bytes)
  /-- What each function for a missing field gave, or nothing after a bug -/
  defaults : Nat → Option (Array Value)

/-- A record that something led to -/
structure Found where
  id : Nat
  old : Nat
  new : UInt16
  /-- Its place in `World.rows` -/
  row : Nat

structure Reading where
  bytes : Bytes
  world : World
  /-- In the order in which something first led to them, which is also the order in which they are read -/
  found : List Found := []

abbrev Rd := StateT Reading Option

/-- What only reads bytes -/
def lift (p : Parse α) : Rd α := fun s => (p s.bytes).map fun (a, bytes) => (a, { s with bytes })

namespace Reader

variable (r : Reader)

/-- Goes past the value of a field that is gone. -/
def skip : Nat → Nat → Parse Unit
  | 0, _ => failure
  | fuel + 1, o => do
    match r.old[o]? with
    | some (.plain kind _) => let _ ← plain kind
    | some (.list of) => let _ ← times (skip fuel of) (← number)
    | some (.map key of) => let _ ← times (do skip fuel key; skip fuel of) (← number)
    | some (.maybe of) => if (← byte) == 1 then skip fuel of
    | some (.record ..) => let _ ← number
    | some (.enum _ error cases) =>
      let place ← number
      if error then if (← byte) == 1 then let _ ← name
      match cases[place]? with
      | some case => case.2.forM (skip fuel)
      | none => failure
    | none => failure

/-- A new record of this kind -/
def make (record : UInt16) (fields : List Value) : Rd Nat := fun s =>
  some (s.world.rows.size, { s with world := s.world.push { mod := r.m, record, fields := fields.toArray } })

/-- An item of the type `t`. Several slots are in a record that nobody sees. -/
def item (t : UInt16) (one : Bool) (value : Rd (List Value)) : Rd Value := do
  let values ← value
  match one, values, r.m.recordOf (r.m.ty t) with
  | true, [v], _ => return v
  | false, _, some (record, _) => return .record ((← r.make record values) + 1)
  | _, _, _ => failure

def isOne (n : UInt16) : Bool := (r.m.slotsOf n).any (·.size = 1)

/-- The interpreter refuses a key that is there twice. -/
def toMap (items : List (Value × Value)) : Option (Array (Key × Value)) :=
  items.foldlM (init := #[]) fun xs (k, v) => k.key?.bind fun k => if xs.any (·.1 = k) then none else some (xs.push (k, v))

/-- Puts each value in its slot. -/
def put : List UInt8 → List Value → List Value → List Value
  | at_ :: more, v :: values, slots => put more values (slots.set at_.toNat v)
  | _, _, slots => slots

/-- The values of a case, into the slots of the enum -/
def parts (value : Nat → UInt16 → Rd (List Value)) : List (Nat × Part) → List Value → Rd (List Value)
  | [], slots => return slots
  | (o, part) :: more, slots => do parts value more (put part.slots.toList (← value o part.shape) slots)

/-- The record with this number. Its fields are read later, and until then they are zero. -/
def lead (id o : Nat) (n record : UInt16) (types : Array UInt16) : Rd Value := fun s =>
  if id = 0 then some (.record 0, s)
  else if !r.entries.any (·.1 = id) then none
  else match s.found.find? (·.id = id) with
    -- One record has one shape.
    | some f => if f.old = o ∧ f.new = n then some (.record (f.row + 1), s) else none
    | none => (r.make record (types.toList.map r.m.zero) s).map fun (row, s) =>
      (.record (row + 1), { s with found := s.found ++ [{ id, old := o, new := n, row }] })

/-- Reads the values of the slots of the shape `n`, which the file has as `o`. -/
def value : Nat → Nat → UInt16 → Rd (List Value)
  | 0, _, _ => failure
  | fuel + 1, o, n => do
    let some old := r.old[o]? | failure
    let some shape := r.m.shapes[n.toNat]? | failure
    let type := shape.slots[0]?.bind r.m.ty
    match old, shape.is, type with
    | .plain kind _, .plain _, _ => return [← lift (plain kind)]
    | .list a, .list b, some (.list t) =>
      let items ← times (r.item t (r.isOne b) (value fuel a b)) (← lift number)
      return [.list items.toArray]
    | .map k a, .map k' b, some (.map kt t) =>
      let one := do
        let key ← r.item kt (r.isOne k') (value fuel k k')
        return (key, ← r.item t (r.isOne b) (value fuel a b))
      match toMap (← times one (← lift number)) with
      | some items => return [.map items]
      | none => failure
    | .maybe a, .maybe b, _ =>
      let isThere := (← lift byte) == 1
      if shape.slots.size = 1 then
        if isThere then return (← value fuel a b).map .some else return [.nil]
      else
        if isThere then return .bool true :: (← value fuel a b)
        else return .bool false :: (shape.slots.toList.drop 1).map r.m.zero
    | .record .., .record .., some (.record record) =>
      let some types := r.m.fieldsOf record | failure
      return [← r.lead (← lift number) o n record types]
    | .enum _ error cases, .enum _ canFail new, _ =>
      let held := r.m.recordOf type
      let slots := (held.map (·.2)).getD shape.slots
      let place ← lift number
      let said ← lift (if error then do if (← byte) == 1 then return some (← text) else return none else return none)
      let values := (slots.toList.map r.m.zero).set 0 (.int (Int64.ofNat place))
      let values := match canFail, said with
        | true, some said => values.set 1 (.some (.text said))
        | _, _ => values
      match cases[place]?, new[place]? with
      | some a, some b =>
        let values ← parts (value fuel) (a.2.zip b.values.toList) values
        match held with
        | some (record, _) => return [.record ((← r.make record values) + 1)]
        | none => return values
      | _, _ => failure
    | _, _, _ => failure

/-! ## Records -/

/-- As which field of this version the file's field at this place is read -/
def target (fields : List (ByteArray × Nat)) (new : List Field) (at_ : Nat) : Option Field :=
  new.find? fun f => find fields f = some at_

/-- What the file has for one field, or nothing when it's gone -/
def oneField (fuel o : Nat) : Option Field → Rd (Option (List Value))
  | some f => some <$> r.value fuel o f.shape
  | none => (fun _ => none) <$> lift (r.skip fuel o)

/-- The same for each -/
def eachField (fuel : Nat) (to : Nat → Option Field) : List (ByteArray × Nat) → Nat → Rd (List (Option (List Value)))
  | [], _ => return []
  | (_, o) :: more, at_ => do
    let one ← r.oneField fuel o (to at_)
    return one :: (← eachField fuel to more (at_ + 1))

/-- The values of a field of this version, from the file or from its function -/
def fieldOf (fields : List (ByteArray × Nat)) (got : List (Option (List Value))) (f : Field) : Option (List Value) :=
  match find fields f with
  | some at_ => got[at_]?.join
  | none => f.default.bind fun k => (r.defaults k.toNat).map (·.toList)

def fields (fuel o : Nat) (n : UInt16) : Rd (List Value) := do
  let some shape := r.m.shapes[n.toNat]? | failure
  match r.old[o]?, shape.is with
  | some (.record _ fields), .record _ new =>
    let got ← r.eachField fuel (target fields new.toList) fields 0
    match new.toList.mapM (r.fieldOf fields got) with
    | some values => return values.flatten
    | none => failure
  | _, _ => failure

/-- All bytes of an entry have to be used. -/
def whole (bytes : Bytes) (x : Rd α) : Rd α := fun s =>
  (x { s with bytes }).bind fun (a, s) => if s.bytes.isEmpty then some (a, s) else none

/-- Puts what was read in place of the zeros. -/
def fill (w : World) (row : Nat) (fields : List Value) : World :=
  { w with rows := w.rows.modify row fun x => { x with fields := fields.toArray } }

/-- The records from this place on, also those that they lead to -/
def records : Nat → Nat → Rd Unit
  | 0, _ => failure
  | fuel + 1, at_ => fun s => match s.found[at_]? with
    | none => some ((), s)
    | some f => (r.entries.find? (·.1 = f.id)).bind fun entry =>
      (whole entry.2 (r.fields fuel f.old f.new) s).bind fun (values, s) =>
        records fuel (at_ + 1) { s with world := fill s.world f.row values }

end Reader

/-- The shapes at the start of the first entry, and what comes after them -/
def shapes (fuel : Nat) (first : Bytes) : Option (List Old × Bytes) := do
  let (shapes, bytes) ← name first
  let old ← olds fuel shapes.data.toList
  if old.all (fun one => one.inside.all (· < old.length)) then return (old, bytes) else none

/-- Reads a state with the shape `root` from its entries, which are under its own name if `names`. The first one starts with the shapes of the release that wrote it. -/
def read (m : Module) (names : Bool) (root : UInt16) (entries : List (Nat × Bytes)) (defaults : Nat → Option (Array Value)) (w : World) (fuel : Nat) :
    Option (Array Value × Reading) := do
  let (old, bytes) ← shapes fuel (((entries.find? (·.1 = 0)).map (·.2)).getD [])
  let _ ← compare m names old fuel [(0, root)] []
  let r : Reader := { m, old, entries, defaults }
  let (values, s) ← Reader.whole bytes (r.value fuel 0 root) { bytes, world := w }
  let ((), s) ← r.records fuel 0 s
  return (values.toArray, s)

end Drip.Saved
