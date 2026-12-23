import Drip.Proof

/-! Lists as places in a memory, with the mark that says a list is shared. An owned list without the mark is changed in place.

`unseen` says that nobody can see that: this interpreter goes along with the one in `Run`, where lists are plain values and a
change can't reach anything else. Both follow the rules of the real check, from `Module.ways`.

It has the instructions that pass a list on, and enough others to get lists, numbers and loops. At any other one it ends with
`leftOut`, and nothing is said about what comes after. Lists hold numbers and lists. -/

namespace Drip.Share

/-! ## The interpreter -/

inductive Val where
  | int (n : Int64)
  /-- The list at this place in memory -/
  | ref (p : Nat)
  /-- What was never written -/
  | junk
  deriving Inhabited

structure Cell where
  marked : Bool
  items : Array Val

abbrev Cells := Array Cell

structure Waiting where
  func : Func
  pc : Nat
  regs : Array Val

structure State where
  func : Func
  pc : Nat := 0
  regs : Array Val
  stack : List Waiting := []
  depth : Nat := 1
  steps : Nat
  cells : Cells := #[]

inductive End where
  | done (results : Array Val) (cells : Cells)
  | bug (b : Bug)
  | wrong
  /-- An instruction that isn't in this file -/
  | leftOut

abbrev Run := Except End

/-- Sets the mark on a list. -/
def share (cells : Cells) : Val → Cells
  | .ref p => cells.modify p fun c => { c with marked := true }
  | _ => cells

namespace State

/-- The bits of a register, whether it's set or not -/
def get (s : State) (r : UInt8) : Run Val :=
  match s.regs[r.toNat]? with | some v => .ok v | none => .error .wrong

def int (s : State) (r : UInt8) : Run Int64 :=
  match s.regs[r.toNat]? with | some (.int n) => .ok n | _ => .error .wrong

/-- The place of a list and what is there -/
def list (s : State) (r : UInt8) : Run (Nat × Cell) :=
  match s.regs[r.toNat]? with
  | some (.ref p) => match s.cells[p]? with | some c => .ok (p, c) | none => .error .wrong
  | _ => .error .wrong

def span (s : State) (b count : Nat) : Run (Array Val) :=
  let values := s.regs.extract b (b + count)
  if values.size = count then .ok values else .error .wrong

def next (s : State) : Run State := .ok { s with pc := s.pc + 1 }

def jump (s : State) (i : Ins) : Run State := .ok { s with pc := i.at }

def put (s : State) (r : UInt8) (v : Val) : Run State :=
  if r.toNat < s.regs.size then .ok { s with regs := s.regs.setIfInBounds r.toNat v, pc := s.pc + 1 } else .error .wrong

def useSteps (s : State) (count : Nat) : Run State :=
  if count ≤ s.steps then .ok { s with steps := s.steps - count } else .error (.bug .Time)

/-- The list at `p`, which register `r` holds, gets these items: in place, or in a copy when it has the mark. -/
def change (s : State) (r : UInt8) (p : Nat) (items : Array Val) : Run State :=
  match s.cells[p]? with
  | none => .error .wrong
  | some c =>
    if c.marked then
      { s with cells := (c.items.foldl share s.cells).push { marked := false, items } }.put r (.ref s.cells.size)
    else { s with cells := s.cells.setIfInBounds p { c with items } }.put r (.ref p)

end State

def fill (values : Array Val) (size : Nat) : Array Val := values ++ Array.replicate (size - values.size) .junk

def State.leave (s : State) (results : Array Val) : Run State :=
  match s.stack with
  | [] => .error (.done results s.cells)
  | f :: rest => .ok { s with
      func := f.func, pc := f.pc + 1, stack := rest, depth := s.depth - 1
      regs := fill (f.regs ++ results) f.func.regs.size }

def step (m : Module) (s : State) : Run State :=
  match s.func.code[s.pc]? with
  | none => .error .wrong
  | some i => match i.op with
    | .Int => s.put i.a (.int i.k.toInt64)
    | .Move => do
      let v ← s.get i.b
      { s with cells := share s.cells v }.put i.a v
    -- `Take` doesn't empty b: the check has to make sure that nobody reads it.
    | .Take | .Lend => do s.put i.a (← s.get i.b)
    | .AddIK => do
      let n := (← s.int i.b).toInt + i.k.toInt
      if (Int64.ofInt n).toInt = n then s.put i.a (.int (Int64.ofInt n)) else .error (.bug .Overflow)
    | .Jump => s.jump i
    | .Back => do (← s.useSteps 1).jump i
    | .JumpLtI => do if (← s.int i.a) < (← s.int i.b) then s.jump i else s.next
    | .Call => do
      let s ← s.useSteps 1
      if maxDepth ≤ s.depth then .error (.bug .Depth)
      else match m.funcs[i.at]? with
        | none => .error .wrong
        | some g => do
          let inputs ← s.span (i.a.toNat + g.beforeInputs) g.inputs.toNat
          .ok { s with
            func := g, pc := 0, depth := s.depth + 1
            regs := fill inputs g.regs.size
            stack := { func := s.func, pc := s.pc, regs := s.regs.extract 0 i.a.toNat } :: s.stack }
    | .Ret => do s.leave (← s.span i.a.toNat s.func.results.size)
    | .Stop => .error (.bug (.Stop i.k))
    | .NewL => { s with cells := s.cells.push { marked := false, items := #[] } }.put i.a (.ref s.cells.size)
    | .GetL => do
      let (_, c) ← s.list i.b
      (match inside (← s.int i.c) c.items.size with
      | some n => { s with cells := share s.cells (c.items.getD n .junk) }.put i.a (c.items.getD n .junk)
      | none => .error (.bug .Range))
    | .SetL => do
      let n ← s.int i.b
      let v ← s.get i.c
      let (p, c) ← s.list i.a
      (match inside n c.items.size with
      | some n => { s with cells := share s.cells v }.change i.a p (c.items.setIfInBounds n v)
      | none => .error (.bug .Range))
    | .Push => do
      let v ← s.get i.b
      let (p, c) ← s.list i.a
      { s with cells := share s.cells v }.change i.a p (c.items.push v)
    | _ => .error .leftOut

def start (f : Func) (steps : Nat) : State := { func := f, regs := fill #[] f.regs.size, steps }

/-- The state after `n` steps, if it hasn't ended. -/
def after (m : Module) (s : State) : Nat → Run State
  | 0 => .ok s
  | n + 1 => step m s >>= (after m · n)

/-! ## What is true of memory

`Shows cells v x`: whoever reads `v` in this memory sees the plain value `x`, with all that is inside. -/

inductive Shows (cells : Cells) : Val → Value → Prop where
  | int : Shows cells (.int n) (.int n)
  | list : cells[p]? = some c → c.items.size = xs.size →
      (∀ (j : Nat) v x, c.items[j]? = some v → xs[j]? = some x → Shows cells v x) → Shows cells (.ref p) (.list xs)

def ShowsAll (cells : Cells) (vs : Array Val) (xs : Array Value) : Prop :=
  vs.size = xs.size ∧ ∀ (j : Nat) v x, vs[j]? = some v → xs[j]? = some x → Shows cells v x

/-- A list without the mark, so it's changed in place. -/
def Bare (cells : Cells) (p : Nat) : Prop := ∃ c, cells[p]? = some c ∧ c.marked = false

/-- Not a list, or one that is there and has the mark. -/
def Marked (cells : Cells) (v : Val) : Prop := ∀ p, v = .ref p → ∃ c, cells[p]? = some c ∧ c.marked = true

/-- The registers of one function: what the check knows, the bits, and the plain values in `Run`. -/
structure Frm where
  st : States
  regs : Array Val
  vals : Array Value

/-- A register that may be read holds the list at `p`. -/
def Frm.Reads (f : Frm) (r p : Nat) : Prop := stateOf f.st r ≠ .unset ∧ f.regs[r]? = some (.ref p)

def Frm.Owns (f : Frm) (r p : Nat) : Prop := stateOf f.st r = .owned ∧ f.regs[r]? = some (.ref p)

theorem Frm.Owns.reads {f : Frm} (h : f.Owns r p) : f.Reads r p := ⟨by rw [h.1]; simp, h.2⟩

/-- What may be read shows its plain value. -/
def Frm.Same (cells : Cells) (f : Frm) : Prop :=
  f.regs.size = f.vals.size ∧
  ∀ r, stateOf f.st r ≠ .unset → ∃ v x, f.regs[r]? = some v ∧ f.vals[r]? = some x ∧ Shows cells v x

/-- In one function, only what is lent from its owner reads the same list without the mark. -/
def Frm.Alone (cells : Cells) (f : Frm) : Prop :=
  ∀ x y p, Bare cells p → x ≠ y → f.Owns x p → f.Reads y p → stateOf f.st y = .lent x

/-- `above` was called later than `below`. It may only read what is owned below, as a lent input, and nobody below may still
read what it owns. -/
def Apart (cells : Cells) (above below : Frm) : Prop :=
  ∀ x y p, Bare cells p → (below.Owns x p → above.Reads y p → stateOf above.st y = .lentInput) ∧
    (above.Owns x p → ¬ below.Reads y p)

/-- What stays true. The functions are in order, with the one that runs first. -/
structure Inv (cells : Cells) (fs : List Frm) : Prop where
  inside : ∀ (q : Nat) c, cells[q]? = some c → ∀ v ∈ c.items, Marked cells v
  same : ∀ f ∈ fs, f.Same cells
  alone : ∀ f ∈ fs, f.Alone cells
  apart : fs.Pairwise (Apart cells)

/-! ## Memory that changes -/

/-- Lists may get the mark, and there may be more of them. -/
def Keeps (cells cells' : Cells) : Prop :=
  ∀ (q : Nat) c, cells[q]? = some c → ∃ c', cells'[q]? = some c' ∧ c'.items = c.items ∧ (c.marked = true → c'.marked = true)

theorem Shows.keep (k : Keeps cells cells') (h : Shows cells v x) : Shows cells' v x := by
  induction h with
  | int => exact .int
  | list hc hs _ ih =>
    obtain ⟨c', hc', hi, _⟩ := k _ _ hc
    exact .list hc' (hi ▸ hs) (hi ▸ ih)

theorem Marked.keep (k : Keeps cells cells') (h : Marked cells v) : Marked cells' v := fun p e => by
  obtain ⟨c, hc, hm⟩ := h p e
  obtain ⟨c', hc', _, hm'⟩ := k _ _ hc
  exact ⟨c', hc', hm' hm⟩

theorem Shows.there (h : Shows cells (.ref p) x) : ∃ c, cells[p]? = some c := by
  cases h; exact ⟨_, by assumption⟩

theorem Bare.back (k : Keeps cells cells') (h : Bare cells' p) (hc : ∃ c, cells[p]? = some c) : Bare cells p := by
  obtain ⟨c, hc⟩ := hc
  obtain ⟨c', hc', _, hm⟩ := k _ _ hc
  obtain ⟨d, hd, hn⟩ := h
  rw [hc'] at hd; cases hd
  refine ⟨c, hc, ?_⟩
  cases e : c.marked with
  | false => rfl
  | true => rw [hm e] at hn; cases hn

theorem Frm.Same.there {f : Frm} (h : f.Same cells) (hr : f.Reads r p) : ∃ c, cells[p]? = some c := by
  obtain ⟨v, x, hv, _, hs⟩ := h.2 r hr.1
  rw [hr.2] at hv; cases hv
  exact hs.there

theorem Inv.keep (h : Inv cells fs) (k : Keeps cells cells')
    (hi : ∀ (q : Nat) c, cells'[q]? = some c → ∀ v ∈ c.items, Marked cells' v) : Inv cells' fs := by
  refine ⟨hi, fun f hf => ?_, fun f hf x y p hb hne hx hy => ?_, ?_⟩
  · refine ⟨(h.same f hf).1, fun r hr => ?_⟩
    obtain ⟨v, x, hv, hx, hs⟩ := (h.same f hf).2 r hr
    exact ⟨v, x, hv, hx, hs.keep k⟩
  · exact h.alone f hf x y p (hb.back k ((h.same f hf).there hy)) hne hx hy
  · refine h.apart.imp_of_mem fun {f g} hf hg ha x y p hb => ⟨fun hx hy => ?_, fun hx hy => ?_⟩
    · exact (ha x y p (hb.back k ((h.same f hf).there hy))).1 hx hy
    · exact (ha x y p (hb.back k ((h.same g hg).there hy))).2 hx hy

theorem keeps_share : Keeps cells (share cells v) := by
  intro q c hc
  unfold share
  split
  · next p =>
    by_cases e : p = q
    · exact ⟨{ c with marked := true }, by simp [Array.getElem?_modify, e, hc], rfl, fun _ => rfl⟩
    · exact ⟨c, by simp [Array.getElem?_modify, e, hc], rfl, id⟩
  · exact ⟨c, hc, rfl, id⟩

theorem share_marks (h : Shows cells v x) : Marked (share cells v) v := by
  intro p e
  subst e
  obtain ⟨c, hc⟩ := h.there
  exact ⟨{ c with marked := true }, by simp [share, Array.getElem?_modify, hc], rfl⟩

theorem Inv.share (h : Inv cells fs) : Inv (share cells v) fs := by
  refine h.keep keeps_share fun q c hc => ?_
  have : ∃ d, cells[q]? = some d ∧ c.items = d.items := by
    unfold Share.share at hc
    split at hc
    · rw [Array.getElem?_modify] at hc
      split at hc
      · next e =>
        obtain ⟨d, hd, e⟩ := Option.map_eq_some_iff.mp hc
        exact ⟨d, hd, by rw [← e]⟩
      · exact ⟨c, hc, rfl⟩
    · exact ⟨c, hc, rfl⟩
  obtain ⟨d, hd, e⟩ := this
  exact fun v hv => (h.inside q d hd v (e ▸ hv)).keep keeps_share

/-- What is in a list has the mark already. So reading an item, and copying a list, never has to set one. -/
theorem share_same (h : Marked cells v) : share cells v = cells := by
  unfold share
  split
  · next p =>
    obtain ⟨c, hc, hm⟩ := h p rfl
    apply Array.ext_getElem?
    intro j
    rw [Array.getElem?_modify]
    split
    · next e => subst e; rw [hc]; cases c; simp_all
    · rfl
  · rfl

theorem share_all {items : List Val} (h : ∀ v ∈ items, Marked cells v) : items.foldl share cells = cells := by
  induction items with
  | nil => rfl
  | cons v vs ih =>
    rw [List.foldl_cons, share_same (h v (.head _))]
    exact ih fun v hv => h v (.tail _ hv)

/-! ## Registers that change -/

/-- Register `r` now has the state `new`, nothing is lent from it, and of the others some may be unset. -/
structure Becomes (st : States) (r : Nat) (new : RegState) (st' : States) : Prop where
  this : stateOf st' r ≠ .unset → stateOf st' r = new
  others : ∀ j, r ≠ j → stateOf st' j ≠ .unset → stateOf st' j = stateOf st j
  lent : ∀ j, r ≠ j → stateOf st' j ≠ .lent r

theorem setState_becomes : Becomes st r new (setState st r new) := by
  refine ⟨fun h => ?_, fun j hne h => ?_, fun j hne h => ?_⟩
  · by_cases hlt : r < st.size
    · simp [stateOf, setState, Array.getD_eq_getD_getElem?, hlt]
    · exact absurd (by simp [stateOf, setState, Array.getD, hlt]) h
  all_goals
    simp only [stateOf, setState, Array.getD_eq_getD_getElem?, Array.getElem?_setIfInBounds, hne, ite_false,
      Array.getElem?_map] at h ⊢
    cases hj : st[j]? with
    | none => simp [hj] at h
    | some x =>
      simp only [hj, Option.map_some, Option.getD_some] at h ⊢
      split at h <;> simp_all

theorem Inv.forget (h : Inv cells (⟨st, regs, vals⟩ :: fs))
    (hst : ∀ r, stateOf st' r ≠ .unset → stateOf st' r = stateOf st r ∧ vals'[r]? = vals[r]?)
    (hsize : vals'.size = vals.size) : Inv cells (⟨st', regs, vals'⟩ :: fs) := by
  have reads : ∀ {r p}, Frm.Reads ⟨st', regs, vals'⟩ r p → Frm.Reads ⟨st, regs, vals⟩ r p :=
    fun hr => ⟨(hst _ hr.1).1 ▸ hr.1, hr.2⟩
  have owns : ∀ {r p}, Frm.Owns ⟨st', regs, vals'⟩ r p → Frm.Owns ⟨st, regs, vals⟩ r p :=
    fun hr => ⟨(hst _ hr.reads.1).1 ▸ hr.1, hr.2⟩
  have hs := h.same _ (.head _)
  have hp := List.pairwise_cons.mp h.apart
  refine ⟨h.inside, fun f hf => ?_, fun f hf => ?_, List.pairwise_cons.mpr ⟨fun g hg x y p hb => ⟨fun hx hy => ?_, ?_⟩, hp.2⟩⟩
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      refine ⟨hs.1.trans hsize.symm, fun r hr => ?_⟩
      obtain ⟨e, e'⟩ := hst r hr
      dsimp only
      rw [e']
      exact hs.2 r (e ▸ hr)
    · exact h.same f (.tail _ hf)
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      exact fun x y p hb hne hx hy => (hst y hy.1).1.trans (h.alone _ (.head _) x y p hb hne (owns hx) (reads hy))
    · exact h.alone f (.tail _ hf)
  · exact (hst y hy.1).1.trans ((hp.1 g hg x y p hb).1 hx (reads hy))
  · exact fun hx => (hp.1 g hg x y p hb).2 (owns hx)

/-- A register is set. When it gets a list without the mark, the others have to fit its new state. -/
theorem Inv.put (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hb : Becomes st r new st') (hx : Shows cells v x)
    (hr : r < regs.size)
    (hv : ∀ p, v = .ref p → Bare cells p →
      (∀ y, r ≠ y → Frm.Owns ⟨st', regs, vals⟩ y p → new = .lent y) ∧
      (new = .owned → ∀ y, r ≠ y → ¬ Frm.Reads ⟨st', regs, vals⟩ y p) ∧
      ∀ g ∈ fs, (∀ y, g.Owns y p → new = .lentInput) ∧ (new = .owned → ∀ y, ¬ g.Reads y p)) :
    Inv cells (⟨st', regs.setIfInBounds r v, vals.setIfInBounds r x⟩ :: fs) := by
  have hs := h.same _ (.head _)
  have hp := List.pairwise_cons.mp h.apart
  -- Of another register, both things are as they were.
  have other : ∀ {y p}, r ≠ y → Frm.Reads ⟨st', regs.setIfInBounds r v, vals.setIfInBounds r x⟩ y p →
      Frm.Reads ⟨st', regs, vals⟩ y p := fun hne hy =>
    ⟨hy.1, by have := hy.2; simpa only [Array.getElem?_setIfInBounds, hne, ite_false] using this⟩
  have before : ∀ {y p}, r ≠ y → Frm.Reads ⟨st', regs, vals⟩ y p → Frm.Reads ⟨st, regs, vals⟩ y p :=
    fun hne hy => ⟨hb.others _ hne hy.1 ▸ hy.1, hy.2⟩
  have this : ∀ {p}, Frm.Reads ⟨st', regs.setIfInBounds r v, vals.setIfInBounds r x⟩ r p → v = .ref p := fun hy => by
    have := hy.2
    simpa [Array.getElem?_setIfInBounds, hr] using this
  refine ⟨h.inside, fun f hf => ?_, fun f hf => ?_, List.pairwise_cons.mpr ⟨fun g hg y z p hbare => ⟨fun hy hz => ?_,
    fun hy hz => ?_⟩, hp.2⟩⟩
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      refine ⟨by simpa using hs.1, fun j hj => ?_⟩
      by_cases e : r = j
      · subst e
        exact ⟨v, x, by simp [hr], by simp [← show regs.size = vals.size from hs.1, hr], hx⟩
      · simp only [Array.getElem?_setIfInBounds, e, ite_false]
        exact hs.2 j (hb.others j e hj ▸ hj)
    · exact h.same f (.tail _ hf)
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      intro y z p hbare hne hy hz
      by_cases ey : r = y
      · subst ey
        have hn := (hb.this hy.reads.1).symm.trans hy.1
        exact absurd (other hne hz) ((hv p (this hy.reads) hbare).2.1 hn z hne)
      · have hy' := other ey hy.reads
        by_cases ez : r = z
        · subst ez
          exact (hb.this hz.1).trans ((hv p (this hz) hbare).1 y ey ⟨hy.1, hy'.2⟩)
        · have hz' := before ez (other ez hz)
          exact (hb.others z ez hz.1).trans
            (h.alone _ (.head _) y z p hbare hne ⟨hb.others y ey hy.reads.1 ▸ hy.1, hy'.2⟩ hz')
    · exact h.alone f (.tail _ hf)
  · by_cases ez : r = z
    · subst ez
      exact (hb.this hz.1).trans (((hv p (this hz) hbare).2.2 g hg).1 y hy)
    · exact (hb.others z ez hz.1).trans ((hp.1 g hg y z p hbare).1 hy (before ez (other ez hz)))
  · by_cases ey : r = y
    · subst ey
      exact ((hv p (this hy.reads) hbare).2.2 g hg).2 ((hb.this hy.reads.1).symm.trans hy.1) z hz
    · exact (hp.1 g hg y z p hbare).2 ⟨hb.others y ey hy.reads.1 ▸ hy.1, (other ey hy.reads).2⟩ hz

/-- A register gets a number, or a list with the mark. -/
theorem Inv.putMarked (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hx : Shows cells v x) (hr : r < regs.size)
    (hv : Marked cells v) :
    Inv cells (⟨setState st r new, regs.setIfInBounds r v, vals.setIfInBounds r x⟩ :: fs) :=
  h.put setState_becomes hx hr fun p e ⟨c, hc, hn⟩ => by
    obtain ⟨d, hd, hm⟩ := hv p e
    rw [hc] at hd; cases hd; rw [hn] at hm; cases hm

/-- A register gets a new list: an empty one, or a copy. -/
theorem Inv.fresh (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hi : ∀ v ∈ ys, Marked cells v)
    (hx : ShowsAll cells ys xs) (hr : r < regs.size) :
    Inv (cells.push ⟨false, ys⟩) (⟨setState st r .owned, regs.setIfInBounds r (.ref cells.size),
      vals.setIfInBounds r (.list xs)⟩ :: fs) := by
  have k : Keeps cells (cells.push ⟨false, ys⟩) := fun q c hc =>
    ⟨c, by rw [Array.getElem?_push_lt (Array.getElem?_eq_some_iff.mp hc).1]
           exact congrArg some (Array.getElem?_eq_some_iff.mp hc).2, rfl, id⟩
  have nobody : ∀ f ∈ Frm.mk st regs vals :: fs, ∀ y, ¬ f.Reads y cells.size := fun f hf y hy => by
    obtain ⟨c, hc⟩ := (h.same f hf).there hy
    simp at hc
  refine (h.keep k fun q c hc v hv => ?_).put setState_becomes ?_ hr fun p e _ => ?_
  · rw [Array.getElem?_push] at hc
    split at hc
    · cases hc; exact (hi v hv).keep k
    · exact (h.inside q c hc v hv).keep k
  · exact .list (c := ⟨false, ys⟩) (by simp) hx.1 fun j v x hv hx' => (hx.2 j v x hv hx').keep k
  · cases e
    have before : ∀ y, r ≠ y → ¬ Frm.Reads ⟨setState st r .owned, regs, vals⟩ y cells.size := fun y hne hy =>
      nobody _ (.head _) y ⟨setState_becomes.others y hne hy.1 ▸ hy.1, hy.2⟩
    exact ⟨fun y hne hy => absurd hy.reads (before y hne), fun _ => before,
      fun g hg => ⟨fun y hy => absurd hy.reads (nobody g (.tail _ hg) y), fun _ => nobody g (.tail _ hg)⟩⟩

/-- Of a list that changes in place, nothing else that holds only marked lists can tell. -/
theorem Shows.other (hi : ∀ (q : Nat) c, cells[q]? = some c → ∀ v ∈ c.items, Marked cells v) (hb : Bare cells p)
    (h : Shows cells v x) (hne : v ≠ .ref p) : Shows (cells.setIfInBounds p new) v x := by
  induction h with
  | int => exact .int
  | @list q c xs hc hs _ ih =>
    have e : p ≠ q := fun e => hne (e ▸ rfl)
    refine .list (c := c) (by simpa only [Array.getElem?_setIfInBounds, e, ite_false] using hc) hs
      fun j v x hv hx => ih j v x hv hx fun e => ?_
    obtain ⟨d, hd, hm⟩ := hi q c hc v (Array.mem_of_getElem? hv) p e
    obtain ⟨d', hd', hn⟩ := hb
    rw [hd] at hd'; cases hd'; rw [hm] at hn; cases hn

theorem marked_ne (hb : Bare cells p) (h : Marked cells v) : v ≠ .ref p := fun e => by
  obtain ⟨d, hd, hm⟩ := h p e
  obtain ⟨d', hd', hn⟩ := hb
  rw [hd] at hd'; cases hd'; rw [hm] at hn; cases hn

/-- The owner changes its list in place. -/
theorem Inv.change (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (ho : Frm.Owns ⟨st, regs, vals⟩ r p)
    (hc : cells[p]? = some c) (hn : c.marked = false) (hi : ∀ v ∈ ys, Marked cells v)
    (hx : ShowsAll cells ys xs) :
    Inv (cells.setIfInBounds p { c with items := ys }) (⟨setState st r .owned, regs.setIfInBounds r (.ref p),
      vals.setIfInBounds r (.list xs)⟩ :: fs) := by
  have hb : Bare cells p := ⟨c, hc, hn⟩
  have hlt := (Array.getElem?_eq_some_iff.mp hc).1
  have hr : r < regs.size := (Array.getElem?_eq_some_iff.mp ho.2).1
  have hbec := setState_becomes (st := st) (r := r) (new := .owned)
  have hp := List.pairwise_cons.mp h.apart
  have hs := h.same _ (.head _)
  -- Nobody else can read it once the register is set again.
  have here : ∀ y, r ≠ y → ¬ Frm.Reads ⟨setState st r .owned, regs, vals⟩ y p := fun y hne hy => by
    have e := hbec.others y hne hy.1
    exact hbec.lent y hne (e.trans (h.alone _ (.head _) r y p hb hne ho ⟨e ▸ hy.1, hy.2⟩))
  have below : ∀ g ∈ fs, ∀ y, ¬ g.Reads y p := fun g hg y => (hp.1 g hg r y p hb).2 ho
  have mark : ∀ {v}, Marked cells v → Marked (cells.setIfInBounds p { c with items := ys }) v := fun {v} hv q e => by
    have hne : p ≠ q := fun e' => marked_ne hb hv (e' ▸ e)
    simpa only [Array.getElem?_setIfInBounds, hne, ite_false] using hv q e
  have bare : ∀ {q}, Bare (cells.setIfInBounds p { c with items := ys }) q → Bare cells q := fun {q} hq => by
    by_cases e : p = q
    · exact e ▸ hb
    · simpa only [Bare, Array.getElem?_setIfInBounds, e, ite_false] using hq
  -- First all but `r`, which the check doesn't know for a moment.
  have h1 : Inv (cells.setIfInBounds p { c with items := ys }) (⟨setState st r .unset, regs, vals⟩ :: fs) := by
    have hbec := setState_becomes (st := st) (r := r) (new := .unset)
    have h0 : Inv cells (⟨setState st r .unset, regs, vals⟩ :: fs) := h.forget (fun j hj => by
      by_cases e : r = j
      · subst e; exact absurd (hbec.this hj) hj
      · exact ⟨hbec.others j e hj, rfl⟩) rfl
    have nobody : ∀ f ∈ Frm.mk (setState st r .unset) regs vals :: fs, ∀ y, ¬ f.Reads y p := fun f hf y hy => by
      rcases List.mem_cons.mp hf with e | hf
      · subst e
        by_cases e : r = y
        · subst e; exact hy.1 (hbec.this hy.1)
        · have e' := hbec.others y e hy.1
          exact hbec.lent y e (e'.trans (h.alone _ (.head _) r y p hb e ho ⟨e' ▸ hy.1, hy.2⟩))
      · exact below f hf y hy
    refine ⟨fun q d hd v hv => ?_, fun f hf => ⟨(h0.same f hf).1, fun j hj => ?_⟩,
      fun f hf x y q hq => h0.alone f hf x y q (bare hq), h0.apart.imp fun ha x y q hq => ha x y q (bare hq)⟩
    · rw [Array.getElem?_setIfInBounds] at hd
      split at hd
      · cases hd; exact mark (hi v hv)
      · exact mark (h.inside q d hd v hv)
    · obtain ⟨v, x, hv, hx, hs⟩ := (h0.same f hf).2 j hj
      exact ⟨v, x, hv, hx, hs.other h.inside hb fun e => nobody f hf j ⟨hj, e ▸ hv⟩⟩
  refine h1.put (new := .owned) ⟨hbec.this, fun j hne hj => ?_, hbec.lent⟩ ?_ hr fun q e _ => ?_
  · have hu := setState_becomes (st := st) (r := r) (new := .unset)
    have e := hbec.others j hne hj
    simp only [stateOf, setState, Array.getD_eq_getD_getElem?, Array.getElem?_setIfInBounds, hne, ite_false]
  · refine .list (c := { c with items := ys }) (by simp [hlt]) hx.1 fun j v x hv hx' => ?_
    exact (hx.2 j v x hv hx').other h.inside hb (marked_ne hb (hi v (Array.mem_of_getElem? hv)))
  · cases e
    exact ⟨fun y hne hy => absurd hy.reads (here y hne), fun _ => here,
      fun g hg => ⟨fun y hy => absurd hy.reads (below g hg y), fun _ => below g hg⟩⟩

/-! ## Calls -/

theorem kept_same (h : keptState a x ≠ .unset) : keptState a x = x ∧ ∀ s, x = .lent s → s < a := by
  cases x <;> simp_all [keptState]

theorem call_kept {st : States} (h : j < a) : stateOf (callState st a count) j = keptState a (stateOf st j) := by
  simp only [stateOf, callState, Array.getD_eq_getD_getElem?, Array.getElem?_mapIdx]
  cases st[j]? <;> simp [h, keptState]

theorem call_result {st : States} (h : ¬ j < a) (hs : stateOf (callState st a count) j ≠ .unset) :
    j < a + count ∧ stateOf (callState st a count) j = .owned := by
  simp only [stateOf, callState, Array.getD_eq_getD_getElem?, Array.getElem?_mapIdx] at hs ⊢
  cases hx : st[j]? with
  | none => simp [hx] at hs
  | some x =>
    simp only [hx, Option.map_some, Option.getD_some, h, ite_false] at hs ⊢
    split at hs
    · next hlt => simp [hlt]
    · exact absurd rfl hs

theorem entry_input {g : Func} (h : stateOf g.entry j ≠ .unset) :
    j < g.inputs.toNat ∧ stateOf g.entry j = if g.lent.getD j false then .lentInput else .owned := by
  simp only [stateOf, Func.entry, Array.getD_eq_getD_getElem?, Array.getElem?_mapIdx] at h ⊢
  cases hx : g.regs[j]? <;> simp_all

theorem give_owned (h : mayGive a false x = true) : x = .owned := by cases x <;> simp_all [mayGive]

theorem get_extract {xs : Array α} (h : (xs.extract b e)[j]? = some x) : xs[b + j]? = some x := by
  rw [Array.getElem?_extract] at h
  split at h
  · exact h
  · cases h

theorem fill_get {xs : Array Val} {j : Nat} (h : (fill xs size)[j]? = some (Val.ref p)) : xs[j]? = some (Val.ref p) := by
  rw [fill, Array.getElem?_append] at h
  split at h
  · exact h
  · rw [Array.getElem?_replicate] at h
    split at h <;> cases h

/-- What a call does: the new function gets the inputs, and the caller keeps what is before `a`. -/
theorem Inv.call {g : Func} (h : Inv cells (⟨st, regs, vals⟩ :: fs))
    (hgive : ∀ j, j < g.inputs.toNat → mayGive a (g.lent.getD j false) (stateOf st (a + g.beforeInputs + j)) = true)
    (hv : (regs.extract (a + g.beforeInputs) (a + g.beforeInputs + g.inputs.toNat)).size = g.inputs.toNat) :
    Inv cells (⟨g.entry, fill (regs.extract (a + g.beforeInputs) (a + g.beforeInputs + g.inputs.toNat)) g.regs.size,
        Drip.fill (vals.extract (a + g.beforeInputs) (a + g.beforeInputs + g.inputs.toNat)) g.regs.size⟩ ::
      ⟨callState st a 0, regs.extract 0 a, vals.extract 0 a⟩ :: fs) := by
  have hs := h.same _ (.head _)
  have hsize : regs.size = vals.size := hs.1
  have hp := List.pairwise_cons.mp h.apart
  -- What the caller keeps, and what an input was in the caller
  have kept : ∀ {r p}, Frm.Reads ⟨callState st a 0, regs.extract 0 a, vals.extract 0 a⟩ r p →
      r < a ∧ Frm.Reads ⟨st, regs, vals⟩ r p ∧ stateOf (callState st a 0) r = stateOf st r ∧
      ∀ s, stateOf st r = .lent s → s < a := fun {r p} hr => by
    have hlt : r < a := Decidable.byContradiction fun hn => by
      have := (call_result hn hr.1).1
      omega
    have e := call_kept (st := st) (count := 0) hlt
    have := kept_same (e ▸ hr.1)
    refine ⟨hlt, ⟨this.1 ▸ e ▸ hr.1, ?_⟩, e.trans this.1, this.2⟩
    have := get_extract hr.2
    rwa [Nat.zero_add] at this
  have input : ∀ {r p}, Frm.Reads ⟨g.entry, fill (regs.extract (a + g.beforeInputs)
        (a + g.beforeInputs + g.inputs.toNat)) g.regs.size, Drip.fill (vals.extract (a + g.beforeInputs)
        (a + g.beforeInputs + g.inputs.toNat)) g.regs.size⟩ r p →
      Frm.Reads ⟨st, regs, vals⟩ (a + g.beforeInputs + r) p ∧
      mayGive a (g.lent.getD r false) (stateOf st (a + g.beforeInputs + r)) = true ∧
      stateOf g.entry r = if g.lent.getD r false then .lentInput else .owned := fun {r p} hr => by
    obtain ⟨hlt, e⟩ := entry_input hr.1
    refine ⟨⟨fun e => ?_, get_extract (fill_get hr.2)⟩, hgive r hlt, e⟩
    have := hgive r hlt
    dsimp only at e
    rw [e] at this
    cases this
  have owned : ∀ {r p}, Frm.Owns ⟨g.entry, fill (regs.extract (a + g.beforeInputs)
        (a + g.beforeInputs + g.inputs.toNat)) g.regs.size, Drip.fill (vals.extract (a + g.beforeInputs)
        (a + g.beforeInputs + g.inputs.toNat)) g.regs.size⟩ r p →
      Frm.Owns ⟨st, regs, vals⟩ (a + g.beforeInputs + r) p := fun {r p} hr => by
    obtain ⟨h1, h2, h3⟩ := input hr.reads
    have e := h3.symm.trans hr.1
    split at e
    · cases e
    · next hl => exact ⟨give_owned (by simpa [hl] using h2), h1.2⟩
  have lentIn : ∀ {r}, stateOf g.entry r = (if g.lent.getD r false then .lentInput else .owned) →
      mayGive a (g.lent.getD r false) (stateOf st (a + g.beforeInputs + r)) = true →
      stateOf st (a + g.beforeInputs + r) ≠ .owned → stateOf g.entry r = .lentInput := fun {r} e hg hn => by
    cases hl : g.lent.getD r false with
    | true => rw [e, hl]; rfl
    | false => rw [hl] at hg; exact absurd (give_owned hg) hn
  refine ⟨h.inside, fun f hf => ?_, fun f hf => ?_, List.pairwise_cons.mpr ⟨fun k hk x y p hb => ?_,
    List.pairwise_cons.mpr ⟨fun k hk x y p hb => ?_, hp.2⟩⟩⟩
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      have hv' : (vals.extract (a + g.beforeInputs) (a + g.beforeInputs + g.inputs.toNat)).size = g.inputs.toNat := by
        rw [Array.size_extract] at hv ⊢; omega
      refine ⟨by simp only [fill, Drip.fill, Array.size_append, Array.size_replicate, hv, hv'], fun r hr => ?_⟩
      obtain ⟨hlt, _⟩ := entry_input hr
      have hg := hgive r hlt
      obtain ⟨v, x, hv1, hx1, hsh⟩ := hs.2 (a + g.beforeInputs + r) (fun e => by dsimp only at e; rw [e] at hg; cases hg)
      dsimp only at hv1 hx1
      have hn : r < min (a + g.beforeInputs + g.inputs.toNat) regs.size - (a + g.beforeInputs) := by
        rw [Array.size_extract] at hv; omega
      have hn' : r < min (a + g.beforeInputs + g.inputs.toNat) vals.size - (a + g.beforeInputs) := by omega
      refine ⟨v, x, ?_, ?_, hsh⟩
      · simp only [fill, Array.getElem?_append, hv, hlt, ite_true]
        rw [Array.getElem?_extract, ite_eq_left hn, hv1]
      · simp only [Drip.fill, Array.getElem?_append, hv', hlt, ite_true]
        rw [Array.getElem?_extract, ite_eq_left hn', hx1]
    · rcases List.mem_cons.mp hf with e | hf
      · subst e
        refine ⟨by simp [hsize], fun r hr => ?_⟩
        have hlt : r < a := Decidable.byContradiction fun hn => by
          have := (call_result hn hr).1
          omega
        dsimp only at hr
        rw [call_kept hlt] at hr
        obtain ⟨v, x, hv1, hx1, hsh⟩ := hs.2 r ((kept_same hr).1 ▸ hr)
        dsimp only at hv1 hx1
        have h1 := (Array.getElem?_eq_some_iff.mp hv1).1
        exact ⟨v, x, by rw [Array.getElem?_extract, ite_eq_left (by omega), Nat.zero_add, hv1],
          by rw [Array.getElem?_extract, ite_eq_left (by omega), Nat.zero_add, hx1], hsh⟩
      · exact h.same f (.tail _ hf)
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      intro x y p hb hne hx hy
      obtain ⟨h1, h2, _⟩ := input hy
      have e := h.alone _ (.head _) _ _ p hb (by omega) (owned hx) h1
      dsimp only at e
      rw [e] at h2
      simp only [mayGive, Bool.and_eq_true, decide_eq_true_eq] at h2
      omega
    · rcases List.mem_cons.mp hf with e | hf
      · subst e
        intro x y p hb hne hx hy
        obtain ⟨_, h1, e1, _⟩ := kept hx.reads
        obtain ⟨_, h2, e2, _⟩ := kept hy
        exact e2.trans (h.alone _ (.head _) x y p hb hne ⟨e1.symm.trans hx.1, h1.2⟩ h2)
      · exact h.alone f (.tail _ hf)
  · rcases List.mem_cons.mp hk with e | hk
    · subst e
      refine ⟨fun hx hy => ?_, fun hx hy => ?_⟩
      · obtain ⟨hlt, h1, e1, _⟩ := kept hx.reads
        obtain ⟨h2, h3, h4⟩ := input hy
        have e := h.alone _ (.head _) x _ p hb (by omega) ⟨e1.symm.trans hx.1, h1.2⟩ h2
        exact lentIn h4 h3 (by dsimp only at e; rw [e]; simp)
      · obtain ⟨hlt, h1, _, h2⟩ := kept hy
        have := h2 _ (h.alone _ (.head _) _ y p hb (by omega) (owned hx) h1)
        omega
    · refine ⟨fun hx hy => ?_, fun hx hy => (hp.1 k hk _ y p hb).2 (owned hx) hy⟩
      obtain ⟨h2, h3, h4⟩ := input hy
      have e := (hp.1 k hk x _ p hb).1 hx h2
      exact lentIn h4 h3 (by dsimp only at e; rw [e]; simp)
  · refine ⟨fun hx hy => ?_, fun hx hy => ?_⟩
    · obtain ⟨_, h1, e1, _⟩ := kept hy
      exact e1.trans ((hp.1 k hk x y p hb).1 hx h1)
    · obtain ⟨_, h1, e1, _⟩ := kept hx.reads
      exact (hp.1 k hk x y p hb).2 ⟨e1.symm.trans hx.1, h1.2⟩ hy

/-- What `Ret` does: the caller gets the results from `a` on, and goes on with what it kept. -/
theorem Inv.ret {count : Nat} (h : Inv cells (⟨st, regs, vals⟩ :: ⟨callState below a 0, kept, keptVals⟩ :: fs))
    (ha : keptVals.size = a) (ho : ∀ j, j < count → stateOf st (b + j) = .owned)
    (hsize : (regs.extract b (b + count)).size = count) :
    Inv cells (⟨callState below a count, fill (kept ++ regs.extract b (b + count)) size,
      Drip.fill (keptVals ++ vals.extract b (b + count)) size⟩ :: fs) := by
  have hs := h.same _ (.head _)
  have hw := h.same _ (.tail _ (.head _))
  have hp := List.pairwise_cons.mp h.apart
  have hq := List.pairwise_cons.mp hp.2
  have hr := hs.1
  have hk := hw.1
  dsimp only at hr hk
  have hsize' : (vals.extract b (b + count)).size = count := by
    rw [Array.size_extract] at hsize ⊢; omega
  -- A register was kept, or it's a result.
  have was : ∀ {r p}, Frm.Reads ⟨callState below a count, fill (kept ++ regs.extract b (b + count)) size,
        Drip.fill (keptVals ++ vals.extract b (b + count)) size⟩ r p →
      (r < a ∧ Frm.Reads ⟨callState below a 0, kept, keptVals⟩ r p ∧
        stateOf (callState below a count) r = stateOf (callState below a 0) r) ∨
      (a ≤ r ∧ Frm.Owns ⟨st, regs, vals⟩ (b + (r - a)) p) := fun {r p} hr' => by
    have hv := fill_get hr'.2
    rw [Array.getElem?_append] at hv
    by_cases hlt : r < a
    · rw [ite_eq_left (by omega)] at hv
      have e : stateOf (callState below a count) r = stateOf (callState below a 0) r := by
        rw [call_kept hlt, call_kept hlt]
      exact .inl ⟨hlt, ⟨e ▸ hr'.1, hv⟩, e⟩
    · rw [ite_eq_right (by omega), show kept.size = a by omega] at hv
      have := (call_result hlt hr'.1).1
      exact .inr ⟨by omega, ho _ (by omega), get_extract hv⟩
  refine ⟨h.inside, fun f hf => ?_, fun f hf => ?_, List.pairwise_cons.mpr ⟨fun k hk' x y p hb => ⟨fun hx hy => ?_,
    fun hx hy => ?_⟩, hq.2⟩⟩
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      refine ⟨by simp only [fill, Drip.fill, Array.size_append, Array.size_replicate, hk, hsize, hsize'], fun r hr' => ?_⟩
      by_cases hlt : r < a
      · dsimp only at hr'
        rw [call_kept hlt, ← call_kept (count := 0) hlt] at hr'
        obtain ⟨v, x, hv, hx, hsh⟩ := hw.2 r hr'
        dsimp only at hv hx
        have h1 : r < kept.size := by omega
        have h2 : r < keptVals.size := by omega
        refine ⟨v, x, ?_, ?_, hsh⟩
        · simp only [fill, Array.getElem?_append, Array.size_append, h1, Nat.lt_add_right, ite_true, hv]
        · simp only [Drip.fill, Array.getElem?_append, Array.size_append, h2, Nat.lt_add_right, ite_true, hx]
      · have hlt' := (call_result hlt hr').1
        obtain ⟨v, x, hv, hx, hsh⟩ := hs.2 (b + (r - a)) (by
          have := ho (r - a) (by omega)
          dsimp only
          rw [this]; simp)
        dsimp only at hv hx
        refine ⟨v, x, ?_, ?_, hsh⟩
        · rw [fill, Array.getElem?_append, ite_eq_left (by rw [Array.size_append]; omega), Array.getElem?_append,
            ite_eq_right (by omega), show kept.size = a by omega, Array.getElem?_extract, ite_eq_left (by
              rw [Array.size_extract] at hsize; omega), hv]
        · rw [Drip.fill, Array.getElem?_append, ite_eq_left (by rw [Array.size_append]; omega), Array.getElem?_append,
            ite_eq_right (by omega), ha, Array.getElem?_extract, ite_eq_left (by
              rw [Array.size_extract] at hsize'; omega), hx]
    · exact h.same f (.tail _ (.tail _ hf))
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      intro x y p hb hne hx hy
      rcases was hx.reads with ⟨_, h1, e1⟩ | ⟨g1, h1⟩ <;> rcases was hy with ⟨_, h2, e2⟩ | ⟨g2, h2⟩
      · exact e2.trans (h.alone _ (.tail _ (.head _)) x y p hb hne ⟨e1.symm.trans hx.1, h1.2⟩ h2)
      · have := (hp.1 _ (.head _) x _ p hb).1 ⟨e1.symm.trans hx.1, h1.2⟩ h2.reads
        cases this.symm.trans h2.1
      · exact absurd h2 ((hp.1 _ (.head _) _ y p hb).2 h1)
      · have := h.alone _ (.head _) _ _ p hb (by omega) h1 h2.reads
        cases this.symm.trans h2.1
    · exact h.alone f (.tail _ (.tail _ hf))
  · rcases was hy with ⟨_, h2, e2⟩ | ⟨_, h2⟩
    · exact e2.trans ((hq.1 k hk' x y p hb).1 hx h2)
    · have := (hp.1 k (.tail _ hk') x _ p hb).1 hx h2.reads
      cases this.symm.trans h2.1
  · rcases was hx.reads with ⟨_, h1, e1⟩ | ⟨_, h1⟩
    · exact (hq.1 k hk' x y p hb).2 ⟨e1.symm.trans hx.1, h1.2⟩ hy
    · exact (hp.1 k (.tail _ hk') _ y p hb).2 h1 hy

/-! ## Both interpreters together -/

/-- The functions that wait, in this memory, in `Run`, and what is known of them. `results` are those of the function above. -/
def Waits (m : Module) : Array UInt16 → List Waiting → List Frame → List Frm → Prop
  | _, [], [], [] => True
  | results, w :: ws, v :: vs, f :: fs =>
    w.func = v.func ∧ w.pc = v.pc ∧ w.regs = f.regs ∧ v.regs = f.vals ∧ m.checkFunc v.func = true ∧
    (∃ st, f.st = callState st v.regs.size 0 ∧
      fits (m.known v.func) (v.pc + 1) (callState st v.regs.size results.size) = true) ∧
    Waits m v.func.results ws vs fs
  | _, _, _, _ => False

/-- They are at the same place, and memory shows the plain values. -/
def Together (m : Module) (o : State) (s : Drip.State) : Prop :=
  o.func = s.func ∧ o.pc = s.pc ∧ o.depth = s.depth ∧ o.steps = s.steps ∧ m.checkFunc s.func = true ∧
  ∃ st fs, (m.known s.func)[s.pc]? = some (some st) ∧ Inv o.cells (⟨st, o.regs, s.regs⟩ :: fs) ∧
    Waits m s.func.results o.stack s.stack fs

/-- Both go on with `P`, or both end in the same way. The proof of `Run` already says that it's never `wrong`. -/
def Both (P : α → β → Prop) : Run α → Drip.Run β → Prop
  | .error .leftOut, _ => True
  | _, .error .wrong => True
  | .ok a, .ok b => P a b
  | .error (.bug b), .error (.bug c) => b = c
  | .error (.done vs cells), .error (.done xs _) => ShowsAll cells vs xs
  | _, _ => False

theorem Both.wrong {P : α → β → Prop} {x : Run α} : Both P x (.error .wrong) := by
  cases x with
  | ok => trivial
  | error e => cases e <;> trivial

theorem Both.leftOut {P : α → β → Prop} {y : Drip.Run β} : Both P (.error .leftOut) y := trivial

/-- `P` holds for what both go on with. -/
theorem Both.known {P : α → β → Prop} {x : Run α} {y : Drip.Run β} (h : Both P x y) :
    Both (fun a b => P a b ∧ y = .ok b) x y := by
  cases y with
  | ok b => cases x with
    | ok a => exact ⟨h, rfl⟩
    | error e => cases e <;> first | exact Both.leftOut | exact h.elim
  | error e' => cases e' with
    | wrong => exact Both.wrong
    | bug c => cases x with
      | ok a => exact h.elim
      | error e => cases e <;> first | exact Both.leftOut | exact h | exact h.elim
    | done xs rows => cases x with
      | ok a => exact h.elim
      | error e => cases e <;> first | exact Both.leftOut | exact h | exact h.elim
    | stopped | rest => cases x with
      | ok a => exact h.elim
      | error e => cases e <;> first | exact Both.leftOut | exact h.elim

theorem Both.bind {P : α → β → Prop} {Q : γ → δ → Prop} {x : Run α} {y : Drip.Run β} {f : α → Run γ}
    {g : β → Drip.Run δ} (h : Both P x y) (hf : ∀ a b, P a b → Both Q (f a) (g b)) : Both Q (x >>= f) (y >>= g) := by
  cases y with
  | ok b => cases x with
    | ok a => exact hf a b h
    | error e => cases e <;> first | exact Both.leftOut | exact h.elim
  | error e' => cases e' with
    | wrong => exact Both.wrong
    | bug c => cases x with
      | ok a => exact h.elim
      | error e => cases e <;> first | exact Both.leftOut | exact h | exact h.elim
    | done xs rows => cases x with
      | ok a => exact h.elim
      | error e => cases e <;> first | exact Both.leftOut | exact h | exact h.elim
    | stopped | rest => cases x with
      | ok a => exact h.elim
      | error e => cases e <;> first | exact Both.leftOut | exact h.elim

variable {m : Module} {o : State} {s : Drip.State} {st : States} {fs : List Frm} {cells : Cells}

theorem same_int (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r.toNat = true) :
    Both (· = ·) (o.int r) (s.int r) := by
  obtain ⟨v, x, hv, hx, hs⟩ := h.2 _ (isSet_iff.mp hr)
  dsimp only at hv hx
  cases hs with
  | int => simp [State.int, Drip.State.int, hv, hx, Both]
  | list => simp only [Drip.State.int, hx]; exact .wrong

theorem same_get (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r.toNat = true) :
    Both (fun v x => o.regs[r.toNat]? = some v ∧ s.regs[r.toNat]? = some x ∧ Shows cells v x) (o.get r) (s.get r) := by
  obtain ⟨v, x, hv, hx, hs⟩ := h.2 _ (isSet_iff.mp hr)
  dsimp only at hv hx
  have : x.isThere = true := by cases hs <;> rfl
  simpa [State.get, Drip.State.get, hv, hx, this, Both] using hs

theorem same_list (h : Frm.Same o.cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r.toNat = true) :
    Both (fun v xs => o.regs[r.toNat]? = some (.ref v.1) ∧ o.cells[v.1]? = some v.2 ∧ ShowsAll o.cells v.2.items xs)
      (o.list r) (s.list r) := by
  obtain ⟨v, x, hv, hx, hs⟩ := h.2 _ (isSet_iff.mp hr)
  dsimp only at hv hx
  cases hs with
  | int => simp only [Drip.State.list, hx]; exact .wrong
  | list hc hsize hi => simp only [State.list, Drip.State.list, hv, hx, hc, Both]; exact ⟨trivial, trivial, hsize, hi⟩

theorem same_span (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : ∀ j, j < count → isSet st (b + j) = true) :
    Both (fun vs xs => vs = o.regs.extract b (b + count) ∧ xs = s.regs.extract b (b + count) ∧ vs.size = count ∧
      ShowsAll cells vs xs) (o.span b count) (s.span b count) := by
  have hsize : o.regs.size = s.regs.size := h.1
  unfold State.span Drip.State.span
  dsimp only
  by_cases hx : (s.regs.extract b (b + count)).size = count ∧ (s.regs.extract b (b + count)).all Value.isThere = true
  · rw [ite_eq_left hx]
    have hc : (o.regs.extract b (b + count)).size = count := by
      have := hx.1; rw [Array.size_extract] at this ⊢; omega
    rw [ite_eq_left hc]
    refine ⟨rfl, rfl, hc, hc.trans hx.1.symm, fun j v x hv hx' => ?_⟩
    obtain ⟨v', x', hv', hx'', hs⟩ := h.2 _ (isSet_iff.mp (hr j (hc ▸ (Array.getElem?_eq_some_iff.mp hv).1)))
    have e := (get_extract hv).symm.trans hv'
    have e' := (get_extract hx').symm.trans hx''
    cases e; cases e'; exact hs
  · rw [ite_eq_right hx]; exact .wrong

/-- Going on at an instruction where the check knows no more than what is true -/
theorem goOn {func : Func} (hf : m.checkFunc func = true) (hk : fits (m.known func) pc st = true)
    (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hw : Waits m func.results stack stack' fs) :
    Together m ⟨func, pc, regs, stack, depth, steps, cells⟩ ⟨func, pc, vals, stack', depth, steps, rows, places⟩ := by
  unfold fits at hk
  split at hk
  · next old e =>
    refine ⟨rfl, rfl, rfl, rfl, hf, old, fs, e, h.forget (fun r hr => ⟨?_, rfl⟩) rfl, hw⟩
    have hlt : r < old.size := Decidable.byContradiction fun hn => hr (by simp [stateOf, Array.getD, hn])
    have := all_true hk r hlt
    simp only [Bool.or_eq_true, beq_iff_eq] at this
    exact this.resolve_left hr
  · cases hk

/-- Sets a register in both. -/
theorem same_put {func : Func} {a : UInt8} (hf : m.checkFunc func = true) (hk : fits (m.known func) (pc + 1) st' = true)
    (hw : Waits m func.results stack stack' fs) (hsize : regs.size = vals.size)
    (h : a.toNat < regs.size → Inv cells (⟨st', regs.setIfInBounds a.toNat v, vals.setIfInBounds a.toNat x⟩ :: fs)) :
    Both (Together m) (State.put ⟨func, pc, regs, stack, depth, steps, cells⟩ a v)
      (Drip.State.put ⟨func, pc, vals, stack', depth, steps, rows, places⟩ a x) := by
  unfold State.put Drip.State.put
  by_cases hlt : a.toNat < regs.size
  · simp only [hlt, hsize ▸ hlt, ite_true]
    exact goOn hf hk (h hlt) hw
  · simp only [hsize ▸ hlt, ite_false]
    exact .wrong

/-- Changes a list in both: here in place or in a copy, and in `Run` as a plain value. -/
theorem same_change {func : Func} {a : UInt8} (hf : m.checkFunc func = true)
    (hk : fits (m.known func) (pc + 1) (setState st a.toNat .owned) = true) (hw : Waits m func.results stack stack' fs)
    (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (ho : Frm.Owns ⟨st, regs, vals⟩ a.toNat p) (hc : cells[p]? = some c)
    (hi : ∀ v ∈ ys, Marked cells v) (hx : ShowsAll cells ys xs) :
    Both (Together m) (State.change ⟨func, pc, regs, stack, depth, steps, cells⟩ a p ys)
      (Drip.State.put ⟨func, pc, vals, stack', depth, steps, rows, places⟩ a (.list xs)) := by
  have hsize := (h.same _ (.head _)).1
  simp only [State.change, hc]
  split
  · have e : c.items.foldl share cells = cells := by
      rw [← Array.foldl_toList]
      exact share_all fun v hv => h.inside p c hc v (Array.mem_toList_iff.mp hv)
    rw [e]
    exact same_put hf hk hw hsize fun hlt => h.fresh hi hx hlt
  · next hn => exact same_put hf hk hw hsize fun _ => h.change ho hc (by simpa using hn) hi hx

theorem same_steps {f : State → Run α} {g : Drip.State → Drip.Run β} (e : o.steps = s.steps)
    (h : ∀ steps, Both P (f { o with steps }) (g { s with steps })) : Both P (o.useSteps n >>= f) (s.useSteps n >>= g) := by
  unfold State.useSteps Drip.State.useSteps
  rw [e]
  split
  · exact h _
  · exact rfl

theorem ShowsAll.get (h : ShowsAll cells vs xs) (hn : n < xs.size) : Shows cells (vs.getD n d) (xs.getD n d') := by
  have hn' : n < vs.size := h.1 ▸ hn
  exact h.2 n _ _ (by simp [Array.getD, hn']) (by simp [Array.getD, hn])

theorem ShowsAll.set (h : ShowsAll cells vs xs) (hv : Shows cells v x) :
    ShowsAll cells (vs.setIfInBounds n v) (xs.setIfInBounds n x) := by
  refine ⟨by simpa using h.1, fun j w y hw hy => ?_⟩
  rw [Array.getElem?_setIfInBounds] at hw hy
  by_cases e : n = j
  · simp only [e, ite_true] at hw hy
    split at hw <;> split at hy <;> cases hw <;> cases hy
    exact hv
  · simp only [e, ite_false] at hw hy
    exact h.2 j w y hw hy

theorem ShowsAll.push (h : ShowsAll cells vs xs) (hv : Shows cells v x) : ShowsAll cells (vs.push v) (xs.push x) := by
  refine ⟨by simpa using h.1, fun j w y hw hy => ?_⟩
  rw [Array.getElem?_push] at hw hy
  rw [h.1] at hw
  split at hw
  · next e => simp only [e, ite_true] at hy; cases hw; cases hy; exact hv
  · next e => simp only [e, ite_false] at hy; exact h.2 j w y hw hy

theorem ShowsAll.keep (k : Keeps cells cells') (h : ShowsAll cells vs xs) : ShowsAll cells' vs xs :=
  ⟨h.1, fun j v x hv hx => (h.2 j v x hv hx).keep k⟩

theorem same_leave (ho : o.func = s.func) (hd : o.depth = s.depth) (hst : o.steps = s.steps)
    (h : Inv o.cells (⟨st, o.regs, s.regs⟩ :: fs)) (hw : Waits m s.func.results o.stack s.stack fs)
    (hr : ∀ j, j < s.func.results.size → stateOf st (b + j) = .owned)
    (hsize : (o.regs.extract b (b + s.func.results.size)).size = s.func.results.size)
    (hx : ShowsAll o.cells (o.regs.extract b (b + s.func.results.size)) (s.regs.extract b (b + s.func.results.size))) :
    Both (Together m) (o.leave (o.regs.extract b (b + s.func.results.size)))
      (s.leave (s.regs.extract b (b + s.func.results.size))) := by
  obtain ⟨func, pc, regs, stack, depth, steps, cells⟩ := o
  obtain ⟨func', pc', vals, stack', depth', steps', rows, places⟩ := s
  dsimp only at ho hd hst h hw hr hsize hx ⊢
  subst ho hd hst
  unfold State.leave Drip.State.leave
  match stack, stack', fs, hw with
  | [], [], [], _ => exact hx
  | ⟨wf, wpc, wregs⟩ :: ws, ⟨vf, vpc, vregs⟩ :: vs, ⟨fst, fregs, fvals⟩ :: fs, ⟨e1, e2, e3, e4, hf, ⟨st0, e5, hk⟩, hw⟩ =>
    dsimp only at e1 e2 e3 e4 e5 hf hk ⊢
    subst e1 e2 e3 e4 e5
    exact goOn hf hk (h.ret rfl hr hsize) hw

/-- What `Take a, b` does. The bits of b stay, and only the check keeps others from reading them. -/
theorem Inv.take (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (ho : stateOf st b = .owned) (hv : regs[b]? = some v)
    (hx : Shows cells v x) (hlt : a < regs.size) :
    Inv cells (⟨setState (setState st b .unset) a .owned, regs.setIfInBounds a v,
      (vals.setIfInBounds b .unset).setIfInBounds a x⟩ :: fs) := by
  have hb := setState_becomes (st := st) (r := b) (new := .unset)
  have h1 : Inv cells (⟨setState st b .unset, regs, vals.setIfInBounds b .unset⟩ :: fs) :=
    h.forget (fun r hr => by
      by_cases e : b = r
      · subst e; exact absurd (hb.this hr) hr
      · exact ⟨hb.others r e hr, by simp [e]⟩) (by simp)
  refine h1.put setState_becomes hx hlt fun p e hbare => ?_
  subst e
  have owns : Frm.Owns ⟨st, regs, vals⟩ b p := ⟨ho, hv⟩
  have hb' := setState_becomes (st := setState st b .unset) (r := a) (new := .owned)
  have nobody : ∀ y, a ≠ y → ¬ Frm.Reads ⟨setState (setState st b .unset) a .owned, regs,
      vals.setIfInBounds b .unset⟩ y p := fun y hy hr => by
    have e1 := hb'.others y hy hr.1
    have hset : stateOf (setState st b .unset) y ≠ .unset := e1 ▸ hr.1
    by_cases e : b = y
    · subst e; exact hset (hb.this hset)
    · have e2 := hb.others y e hset
      exact hb.lent y e (e2.trans (h.alone _ (.head _) _ y p hbare e owns ⟨e2 ▸ hset, hr.2⟩))
  have below := (List.pairwise_cons.mp h.apart).1
  exact ⟨fun y hy ho' => absurd ho'.reads (nobody y hy), fun _ => nobody, fun g hg =>
    ⟨fun y ho' => absurd ho'.reads ((below g hg _ y p hbare).2 owns), fun _ y => (below g hg _ y p hbare).2 owns⟩⟩

/-- What `Lend a, b` does. -/
theorem Inv.lend (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hset : stateOf st b ≠ .unset) (hv : regs[b]? = some v)
    (hx : Shows cells v x) (hlt : a < regs.size) :
    Inv cells (⟨setState st a (lendState st b), regs.setIfInBounds a v, vals.setIfInBounds a x⟩ :: fs) := by
  refine h.put setState_becomes hx hlt fun p e hbare => ?_
  subst e
  have reads : Frm.Reads ⟨st, regs, vals⟩ b p := ⟨hset, hv⟩
  have hb := setState_becomes (st := st) (r := a) (new := lendState st b)
  have lent : lendState st b ≠ .owned := by
    unfold lendState; split
    · simp
    · next h => exact h
  refine ⟨fun y hy ho => ?_, fun e => absurd e lent, fun g hg => ⟨fun y ho => ?_, fun e => absurd e lent⟩⟩
  · have ho : Frm.Owns ⟨st, regs, vals⟩ y p := ⟨(hb.others y hy ho.reads.1).symm.trans ho.1, ho.2⟩
    by_cases e : y = b
    · have := ho.1; subst e; dsimp only at this; simp [lendState, this]
    · have := h.alone _ (.head _) y _ p hbare e ho reads
      simp [lendState, show stateOf st b = .lent y from this]
  · have := ((List.pairwise_cons.mp h.apart).1 g hg y _ p hbare).1 ho reads
    simp [lendState, show stateOf st b = .lentInput from this]

/-- One step keeps both together, or both end in the same way. -/
theorem step_same (hm : m.check = true) (g : Good m last s) (h : Together m o s) : Both (Together m) (step m o) (m.step s) := by
  obtain ⟨func, pc, regs, stack, depth, steps, cells⟩ := o
  have hregs : s.func.regs.size = s.regs.size := by obtain ⟨_, _, g⟩ := g; exact g.regs.1
  clear g
  obtain ⟨func', pc', vals, stack', depth', steps', rows, places⟩ := s
  obtain ⟨e1, e2, e3, e4, hf, st, fs, hknown, h, hw⟩ := h
  dsimp only at e1 e2 e3 e4 hf hknown h hw hregs
  subst e1 e2 e3 e4
  obtain ⟨i, hi, hc, _, hl⟩ := func_ins hf hknown
  have hs := h.same _ (.head _)
  have hsize : regs.size = vals.size := hs.1
  unfold step Module.step
  simp only [hi]
  unfold Module.waysOn at hl
  cases hop : i.op <;> simp only [hop] at hl ⊢ <;>
    try simp only [Bool.and_eq_true, bne_iff_ne, leads_if, leads_nil, leads_one, leads_two] at hl
  case Int => exact same_put hf hl hw hsize fun hlt => h.putMarked .int hlt fun _ e => by cases e
  case Move =>
    refine (same_get hs hl.1).bind fun v x ⟨_, _, hx⟩ => ?_
    exact same_put hf hl.2 hw hsize fun hlt => h.share.putMarked (hx.keep keeps_share) hlt (share_marks hx)
  case Take =>
    obtain ⟨⟨_, ho⟩, hk⟩ := hl
    refine (same_get hs (owned_set ho)).bind fun v x ⟨hv, _, hx⟩ => ?_
    exact same_put hf hk hw (by simpa using hsize) (h.take (isOwned_iff.mp ho) hv hx)
  case Lend =>
    obtain ⟨⟨hset, _⟩, hk⟩ := hl
    refine (same_get hs hset).bind fun v x ⟨hv, _, hx⟩ => ?_
    exact same_put hf hk hw hsize (h.lend (isSet_iff.mp hset) hv hx)
  case AddIK =>
    refine (same_int hs hl.1).bind fun n _ e => ?_
    subst e
    dsimp only [Drip.whole]
    split
    · exact same_put hf hl.2 hw hsize fun hlt => h.putMarked .int hlt fun _ e => by cases e
    · exact rfl
  case Jump => exact goOn hf hl h hw
  case Back => exact same_steps rfl fun n => goOn hf hl h hw
  case JumpLtI =>
    refine (same_int hs hl.1.1).bind fun _ _ e => (same_int hs hl.1.2).bind fun _ _ e' => ?_
    subst e e'
    split
    · exact goOn hf hl.2.2 h hw
    · exact goOn hf hl.2.1 h hw
  case Call =>
    refine same_steps rfl fun n => ?_
    dsimp only
    split
    · exact rfl
    · cases hg : m.funcs[i.at]? with
      | none => exact .wrong
      | some g =>
        simp only [hg, leads_if, leads_one] at hl
        have hgive := all_true hl.1
        simp only [Drip.need]
        refine (same_span hs fun j hj => ?_).bind fun vs xs ⟨e1, e2, hc', _⟩ => ?_
        · rw [isSet_iff]
          intro e
          have := hgive j hj
          rw [e] at this
          cases this
        subst e1 e2
        have hgood := func_good hm hg
        have ha : (vals.extract 0 i.a.toNat).size = i.a.toNat := by
          simp only [Module.checkIns, hop, hg, Bool.and_eq_true] at hc
          obtain ⟨_, ha⟩ := Option.isSome_iff_exists.mp hc.2.1.1.1
          have := reg_lt ha
          rw [Array.size_extract]; omega
        exact goOn hgood (func_entry hgood) (h.call hgive hc')
          ⟨rfl, rfl, rfl, rfl, hf, ⟨st, by rw [ha], by rw [ha]; exact hl.2⟩, hw⟩
  case Ret =>
    have ho : ∀ j, j < func.results.size → stateOf st (i.a.toNat + j) = .owned := fun j hj =>
      isOwned_iff.mp (all_true hl.1 j hj)
    refine (same_span hs fun j hj => by rw [isSet_iff, ho j hj]; simp).bind fun vs xs ⟨e1, e2, hc, hx⟩ => ?_
    subst e1 e2
    exact same_leave (o := ⟨func, pc, regs, stack, depth, steps, cells⟩)
      (s := ⟨func, pc, vals, stack', depth, steps, rows, places⟩) rfl rfl rfl h hw ho hc hx
  case Stop => exact rfl
  case NewL =>
    exact same_put hf hl hw hsize fun hlt => h.fresh (by simp) ⟨rfl, by simp⟩ hlt
  case GetL =>
    refine (same_list hs hl.1.1).bind fun ⟨p, c⟩ xs ⟨_, hc, hx⟩ => (same_int hs hl.1.2).bind fun n _ e => ?_
    subst e
    dsimp only at hc hx ⊢
    rw [show c.items.size = xs.size from hx.1]
    cases hn : inside n xs.size with
    | none => exact rfl
    | some k =>
      have hlt := inside_lt hn
      have hm : Marked cells (c.items.getD k .junk) := h.inside p c hc _ (getD_mem (hx.1 ▸ hlt))
      dsimp only
      rw [share_same hm]
      exact same_put hf hl.2 hw hsize fun hr => h.putMarked (hx.get hlt) hr hm
  case SetL =>
    refine (same_int hs hl.1.1.1).bind fun n _ e => (same_get hs hl.1.1.2).bind fun v x ⟨_, _, hv⟩ =>
      (same_list hs (owned_set hl.1.2)).bind fun ⟨p, c⟩ xs ⟨hp, hc, hx⟩ => ?_
    subst e
    dsimp only at hc hx hp ⊢
    rw [show c.items.size = xs.size from hx.1]
    cases hn : inside n xs.size with
    | none => exact rfl
    | some k =>
      dsimp only
      rw [clear_put]
      obtain ⟨c', hc', _⟩ := keeps_share (v := v) p c hc
      refine same_change hf hl.2 hw h.share ⟨isOwned_iff.mp hl.1.2, hp⟩ hc' (fun w hw' => ?_)
        ((hx.keep keeps_share).set (hv.keep keeps_share))
      rcases mem_set hw' with hw' | hw'
      · exact (h.inside p c hc w hw').keep keeps_share
      · subst hw'; exact share_marks hv
  case Push =>
    refine (same_get hs hl.1.1).bind fun v x ⟨_, _, hv⟩ =>
      (same_list hs (owned_set hl.1.2)).bind fun ⟨p, c⟩ xs ⟨hp, hc, hx⟩ => ?_
    dsimp only at hc hx hp ⊢
    rw [clear_put]
    obtain ⟨c', hc', _⟩ := keeps_share (v := v) p c hc
    refine same_change hf hl.2 hw h.share ⟨isOwned_iff.mp hl.1.2, hp⟩ hc' (fun w hw' => ?_)
      ((hx.keep keeps_share).push (hv.keep keeps_share))
    rcases Array.mem_push.mp hw' with hw' | hw'
    · exact (h.inside p c hc w hw').keep keeps_share
    · subst hw'; exact share_marks hv
  all_goals exact Both.leftOut

/-! ## A whole run -/

theorem start_together (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) (h0 : f.inputs = 0) :
    Together m (start f steps) (m.start f steps) :=
  have hf := func_good hm h
  have unset : ∀ j, stateOf f.entry j = .unset := fun j => Decidable.byContradiction fun hj => by
    have := (entry_input hj).1
    simp [h0] at this
  goOn (fs := []) hf (func_entry hf) ⟨by simp, fun g hg => by
      cases List.mem_singleton.mp hg
      exact ⟨by simp [fill, Drip.fill], fun r hr => absurd (unset r) hr⟩, fun g hg => by
      cases List.mem_singleton.mp hg
      exact fun x y p _ _ _ hy => absurd (unset y) hy.1, by simp⟩ trivial

theorem after_together (hm : m.check = true) (g : Good m last s) (h : Together m o s) (n : Nat) :
    Both (Together m) (after m o n) (m.after s n) := by
  induction n generalizing o s with
  | zero => exact h
  | succ n ih =>
    have hg := step_good hm g
    refine (step_same hm g h).known.bind fun _ b ⟨h, e⟩ => ih ?_ h
    rw [e] at hg
    exact hg

/-- Whatever a module that passes the check does, this interpreter with its changes in place does the same as the one with
plain values: it's at the same instruction with registers that show the same values, or it ends with the same bug, or with
results that show the same values. -/
theorem unseen (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) (h0 : f.inputs = 0) (steps n : Nat) :
    match after m (start f steps) n with
    | .ok o => ∃ s, m.after (m.start f steps) n = .ok s ∧ Together m o s
    | .error (.done vs cells) => ∃ xs w, m.after (m.start f steps) n = .error (.done xs w) ∧ ShowsAll cells vs xs
    | .error (.bug b) => m.after (m.start f steps) n = .error (.bug b)
    | .error .wrong => False
    | .error .leftOut => True := by
  have hs := after_together hm (start_good hm h h0) (start_together (steps := steps) hm h h0) n
  have hg := after_good hm (start_good (steps := steps) hm h h0) n
  cases ey : m.after (m.start f steps) n with
  | ok s =>
    rw [ey] at hs
    cases ex : after m (start f steps) n with
    | ok o => rw [ex] at hs; exact ⟨s, rfl, hs⟩
    | error e => rw [ex] at hs; cases e <;> first | exact hs.elim | trivial
  | error e' =>
    rw [ey] at hs hg
    cases e' with
    | wrong => exact hg.elim
    | bug c =>
      cases ex : after m (start f steps) n with
      | ok o => rw [ex] at hs; exact hs.elim
      | error e =>
        rw [ex] at hs
        cases e with
        | bug b => cases (show b = c from hs); rfl
        | leftOut => trivial
        | _ => exact hs.elim
    | done xs rows =>
      cases ex : after m (start f steps) n with
      | ok o => rw [ex] at hs; exact hs.elim
      | error e =>
        rw [ex] at hs
        cases e with
        | done vs cells => exact ⟨xs, rows, rfl, hs⟩
        | leftOut => trivial
        | _ => exact hs.elim
    | stopped | rest =>
      cases ex : after m (start f steps) n with
      | ok o => rw [ex] at hs; exact hs.elim
      | error e => rw [ex] at hs; cases e <;> first | trivial | exact hs.elim

/-- A list without the mark is never owned by two registers, in one function or in two, and never inside another list.
`Together` has this `Inv` at each moment. -/
theorem one_owner (h : Inv cells fs) (hb : Bare cells p) :
    (∀ f ∈ fs, ∀ x y, f.Owns x p → f.Owns y p → x = y) ∧
    fs.Pairwise (fun f g => ∀ x y, ¬ (f.Owns x p ∧ g.Owns y p)) ∧
    ∀ (q : Nat) c, cells[q]? = some c → .ref p ∉ c.items := by
  refine ⟨fun f hf x y hx hy => ?_, h.apart.imp fun ha x y hxy => (ha x y p hb).2 hxy.1 hxy.2.reads, fun q c hc hv =>
    marked_ne hb (h.inside q c hc _ hv) rfl⟩
  refine Decidable.byContradiction fun hne => ?_
  have := h.alone f hf x y p hb hne hx hy.reads
  cases this.symm.trans hy.1

/-! ## The rules are needed

Each module but the first three breaks one rule. The check refuses it, and here someone sees a change that isn't theirs. So the
theorem isn't true only because this memory couldn't show a mistake. -/

private def small (main : Func) (other : Func := { code := #[{ op := .Ret }] }) : Module :=
  { types := #[.int, .list 0], funcs := #[main, other] }

/-- The number that function 0 gives in memory, and the one with plain values -/
private def both (m : Module) : Option Int64 × Option Int64 :=
  let f := m.funcs.getD 0 {}
  (match after m (start f 100) 100 with | .error (.done #[.int n] _) => some n | _ => none,
    match m.after (m.start f 100) 100 with | .error (.done #[.int n] _) => some n | _ => none)

/-- A function with two lists and two numbers. It ends with the first item of the list in register `r`. -/
private def first (r : UInt8) (code : Array Ins) : Func :=
  { results := #[0], regs := #[1, 1, 0, 0],
    code := code ++ #[{ op := .Int, a := 3 }, { op := .GetL, a := 2, b := r, c := 3 }, { op := .Ret, a := 2 }] }

/-- Puts 7 in the list `r`. -/
private def add (r : UInt8) : Array Ins := #[{ op := .Int, a := 2, k := 7 }, { op := .Push, a := r, b := 2 }]

private def new : Array Ins := #[{ op := .NewL, a := 0 }]

-- Taken and then changed, and shared and then changed
private def taken := small (first 1 (new ++ add 0 ++ #[{ op := .Take, a := 1, b := 0 }] ++ add 1))
#guard taken.check && both taken == (some 7, some 7)

private def moved := small (first 1 (new ++ #[{ op := .Move, a := 1, b := 0 }] ++ add 0))
#guard moved.check && both moved == (none, none)

-- One list is lent to a function and another given to it, which it changes.
private def called := small
  { results := #[0], regs := #[0, 1, 1], code := #[
    { op := .NewL, a := 1 }, { op := .NewL, a := 2 }, { op := .Call, a := 0, k := 1 }, { op := .Ret }] }
  { first 1 (add 1) with inputs := 2, lent := #[true, false] }
#guard called.check && both called == (some 7, some 7)

-- What is lent can't be read after its owner changed it.
private def lent := small (first 1 (new ++ #[{ op := .Lend, a := 1, b := 0 }] ++ add 0))
#guard !lent.check && both lent == (some 7, none)

-- What is lent can't be changed.
private def notOwned := small (first 0 (new ++ #[{ op := .Lend, a := 1, b := 0 }] ++ add 1))
#guard !notOwned.check && both notOwned == (some 7, none)

-- What was taken can't be read.
private def gone := small (first 0 (new ++ #[{ op := .Take, a := 1, b := 0 }] ++ add 1))
#guard !gone.check && both gone == (some 7, none)

-- An input that is only read can't be lent from another input of the same call.
private def twice := small
  { results := #[0], regs := #[0, 1, 1], code := #[
    { op := .NewL, a := 2 }, { op := .Lend, a := 1, b := 2 }, { op := .Call, a := 0, k := 1 }, { op := .Ret }] }
  { first 0 (add 1) with inputs := 2, lent := #[true, false] }
#guard !twice.check && both twice == (some 7, none)

-- An input that is only read can't be given back.
private def back := small
  { results := #[0], regs := #[1, 1, 1, 0], code := #[
    { op := .NewL, a := 0 }, { op := .Lend, a := 2, b := 0 }, { op := .Call, a := 1, k := 1 },
    { op := .Int, a := 3, k := 7 }, { op := .Push, a := 1, b := 3 },
    { op := .Int, a := 3 }, { op := .GetL, a := 3, b := 0, c := 3 }, { op := .Ret, a := 3 }] }
  { inputs := 1, lent := #[true], results := #[1], regs := #[1], code := #[{ op := .Ret }] }
#guard !back.check && both back == (some 7, none)

end Drip.Share
