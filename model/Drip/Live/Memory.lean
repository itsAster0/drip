/-! What the state holds, and the notes that `else undo` and bugs use.

One place for values, whatever they belong to: the state of a scope and the fields of a record are both cells. The notes
are one list for the whole engine, newest first. -/

namespace Drip.Live

/-- A slot. Only one difference matters here: whether it holds the number of a row, because cleanup moves those. -/
inductive Val where
  | num (n : Int)
  | row (r : Nat)
  deriving DecidableEq, Repr

inductive Cell where
  | slot (scope name : Nat)
  | field (row name : Nat)
  deriving DecidableEq, Repr

abbrev Cells := List (Cell × Val)

/-- A cell that was never set holds zero. -/
def look (c : Cell) : Cells → Val
  | [] => .num 0
  | (d, v) :: rest => if d = c then v else look c rest

def put (c : Cell) (v : Val) (cells : Cells) : Cells := (c, v) :: cells.filter (·.1 ≠ c)

/-- Only numbers are added. -/
def Val.plus : Val → Int → Val
  | .num n, d => .num (n + d)
  | .row r, _ => .row r

/-- What a write does to the value that is there -/
inductive What where
  /-- `=`, whatever was there -/
  | set (v : Val)
  /-- `+=` or `-=` -/
  | add (d : Int)
  deriving DecidableEq, Repr

def What.on : What → Val → Val
  | .set v, _ => v
  | .add d, v => v.plus d

def What.more : What → Option Int
  | .set _ => none
  | .add d => some d

/-- Two that come right after each other are one: an addition only when both are. -/
def both : Option Int → Option Int → Option Int
  | some a, some b => some (a + b)
  | _, _ => none

/-- What a cell held before a task first changed it. `part` counts the task's pauses. -/
structure Note where
  task : Nat
  part : Nat
  cell : Cell
  old : Val
  /-- What was added since, when nothing in this part set the cell -/
  more : Option Int
  /-- Its task is over. It's only there because an older one can still go back below it, and then this is added again. -/
  final : Bool := false
  deriving DecidableEq, Repr

structure Mem where
  cells : Cells := []
  notes : List Note := []
  rows : Nat := 0
  deriving Repr

def Note.isOf (task part : Nat) (n : Note) : Bool := !n.final && n.task = task && n.part = part

/-- The newest note for this cell stands for one more write. -/
def again (c : Cell) (w : What) : List Note → List Note
  | [] => []
  | n :: rest => if n.cell = c then { n with more := both n.more w.more } :: rest else n :: again c w rest

/-- A change makes a note, unless the newest note for this cell is from the same part of the same task. -/
def Mem.write (m : Mem) (task part : Nat) (c : Cell) (w : What) : Mem :=
  let noted := (m.notes.find? (·.cell = c)).any (·.isOf task part)
  { m with
    cells := put c (w.on (look c m.cells)) m.cells
    notes := if noted then again c w m.notes else { task, part, cell := c, old := look c m.cells, more := w.more } :: m.notes }

/-- What a cell holds once the notes that `taken` picks are gone, if it held `v` above them. **What another task set stops it, and what
another one added is added again to what is there without them.** -/
def under (taken : Note → Bool) (c : Cell) (v : Val) : List Note → Val
  | [] => v
  | n :: rest =>
    if n.cell = c then
      if taken n then under taken c n.old rest
      else match n.more with
        | none => v
        | some d => if rest.any fun x => taken x && x.cell = c then (under taken c n.old rest).plus d else v
    else under taken c v rest

/-- An addition that is final goes with the last older note for its cell. -/
def sift : List Note → List Note
  | [] => []
  | n :: rest =>
    let below := sift rest
    if n.final && !below.any (·.cell = n.cell) then below else n :: below

/-- The notes that stay. **Where one stood above a note that goes, it now remembers what is there without that one.** -/
def relink (taken : Note → Bool) : List Note → List Note
  | [] => []
  | n :: rest =>
    if taken n then relink taken rest
    else { n with old := under taken n.cell n.old rest } :: relink taken rest

/-- Takes back what the picked notes stand for. -/
def Mem.back (m : Mem) (taken : Note → Bool) : Mem :=
  { m with
    cells := (m.notes.filter taken).foldl (fun cells n => put n.cell (under taken n.cell (look n.cell m.cells) m.notes) cells)
      m.cells
    notes := sift (relink taken m.notes) }

/-- The task's changes are final. Below what it set, older notes for the same cell go too, because nothing can go back below it. What it
added has to be added again when an older note goes back, so such a note stays, until `sift` finds that none is left. -/
def settle (task : Nat) : List Cell → List Note → List Note
  | _, [] => []
  | over, n :: rest =>
    if n.cell ∈ over then settle task over rest
    else if n.task = task then
      if n.more.isNone then settle task (n.cell :: over) rest else { n with final := true } :: settle task over rest
    else n :: settle task over rest

def Note.give (task to part : Nat) (n : Note) : Note :=
  if !n.final && n.task = task then { n with task := to, part } else n

/-- Everything that the engine does to memory, apart from cleanup. -/
inductive Op where
  | write (task part : Nat) (c : Cell) (w : What)
  /-- A new record -/
  | make
  /-- Takes back what the task changed from this part on -/
  | back (task part : Nat)
  | settle (task : Nat)
  /-- What the task changed belongs to that part of another one from now on -/
  | give (task to part : Nat)
  /-- Drops the state that isn't there any more. `keep` gets a scope and a name. -/
  | keep (keep : Nat → Nat → Bool)
  /-- The first value of a state. Nobody can take it back. When a note still stands for this state, it isn't new, and nothing
  happens. -/
  | first (scope name : Nat) (n : Int)

def Cell.kept (keep : Nat → Nat → Bool) : Cell → Bool
  | .slot scope name => keep scope name
  | .field .. => true

def Mem.act (m : Mem) : Op → Mem
  | .write task part c w => m.write task part c w
  | .make => { m with rows := m.rows + 1 }
  | .back task part => m.back fun n => !n.final && n.task = task && part ≤ n.part
  | .settle task => { m with notes := sift (Live.settle task [] m.notes) }
  | .give task to part => { m with notes := m.notes.map (·.give task to part) }
  | .keep keep => { m with
      cells := m.cells.filter (·.1.kept keep)
      notes := m.notes.filter (·.cell.kept keep) }
  | .first scope name n =>
    if m.notes.any (·.cell = .slot scope name) then m else { m with cells := put (.slot scope name) (.num n) m.cells }

/-! ## Cleanup

Rows move by changing places, two at a time. Any order of rows can be made that way. Then the rows from some number on
are cut off, and their numbers are used again. -/

def places (i j r : Nat) : Nat := if r = i then j else if r = j then i else r

def Val.move (p : Nat → Nat) : Val → Val
  | .num n => .num n
  | .row r => .row (p r)

def Cell.move (p : Nat → Nat) : Cell → Cell
  | .slot scope name => .slot scope name
  | .field r name => .field (p r) name

def What.move (p : Nat → Nat) : What → What
  | .set v => .set (v.move p)
  | .add d => .add d

def Note.move (p : Nat → Nat) (n : Note) : Note := { n with cell := n.cell.move p, old := n.old.move p }

def Mem.move (p : Nat → Nat) (m : Mem) : Mem :=
  { m with cells := m.cells.map fun (c, v) => (c.move p, v.move p), notes := m.notes.map (·.move p) }

def Val.below (n : Nat) : Val → Bool
  | .num _ => true
  | .row r => r < n

def What.below (n : Nat) : What → Bool
  | .set v => v.below n
  | .add _ => true

def Cell.below (n : Nat) : Cell → Bool
  | .slot .. => true
  | .field r _ => r < n

def Note.below (n : Nat) (note : Note) : Bool := note.cell.below n && note.old.below n

/-- Nothing that stays needs a row from `n` on. **The notes count too.** -/
def Mem.canCut (m : Mem) (n : Nat) : Bool :=
  n ≤ m.rows && m.notes.all (·.below n) && m.cells.all fun (c, v) => !c.below n || v.below n

def Mem.cut (m : Mem) (n : Nat) : Mem := { m with cells := m.cells.filter (·.1.below n), rows := n }

end Drip.Live
