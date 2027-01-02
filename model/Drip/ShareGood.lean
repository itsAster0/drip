import Drip.Proof
import Drip.Share

/-! `unseen` says that nobody can see a change in place: the interpreter in [Share](Share.lean) goes along with the one in
`Run`, where lists and maps are plain values and a change can't reach anything else. Both follow the rules of the real check, from
`Module.ways`. -/

namespace Drip.Share

/-! ## What is true of memory

`Shows cells v x`: whoever reads `v` in this memory sees the plain value `x`, with all that is inside. -/

/-- Neither a list, a map, a function nor an optional value that is there -/
def _root_.Drip.Value.isPlain : Value → Bool
  | .list _ | .map _ | .some _ | .func _ _ | .unset => false
  | _ => true

/-- The keys and items of a list or map -/
def _root_.Drip.Value.parts : Value → Option (Option (Array Key) × Array Value)
  | .list xs => some (none, xs)
  | .map xs => some (some (xs.map (·.1)), xs.map (·.2))
  | _ => none

/-- The list or map that a value is, or that is in an optional value, or what a function took along -/
def Val.list? : Val → Option Nat
  | .ref p => Option.some p
  | .some v => v.list?
  | .func _ p => Option.some p
  | _ => none

/-- Not a list or map, or one that is there and is shared. -/
def Marked (cells : Cells) (v : Val) : Prop := ∀ p, v.list? = some p → ∃ c, cells[p]? = some c ∧ c.owner = .shared

inductive Shows (cells : Cells) : Val → Value → Prop where
  | plain : x.isPlain = true → Shows cells (.plain x) x
  | opt : Marked cells v → Shows cells v x → Shows cells (.some v) (.some x)
  | ref : cells[p]? = some c → x.parts = some (c.keys, xs) → c.items.size = xs.size →
      (∀ (j : Nat) v y, c.items[j]? = some v → xs[j]? = some y → Shows cells v y) → Shows cells (.ref p) x
  | func : cells[p]? = some c → c.owner = .shared → c.items.size = xs.size →
      (∀ (j : Nat) v y, c.items[j]? = some v → xs[j]? = some y → Shows cells v y) → Shows cells (.func k p) (.func k xs)

def ShowsAll (cells : Cells) (vs : Array Val) (xs : Array Value) : Prop :=
  vs.size = xs.size ∧ ∀ (j : Nat) v x, vs[j]? = some v → xs[j]? = some x → Shows cells v x

theorem Shows.sortKey (h : Shows cells v x) : v.sortKey = x.sortKey := by
  cases h with
  | func => rfl
  | plain => rfl
  | opt => rfl
  | ref _ h => cases x <;> first | rfl | cases h

theorem same_keys (h : ShowsAll cells vs xs) : vs.map Val.sortKey = xs.map Value.sortKey := by
  refine Array.ext (by simpa using h.1) fun j h1 h2 => ?_
  simp only [Array.size_map] at h1 h2
  simp only [Array.getElem_map]
  exact (h.2 j _ _ (Array.getElem?_eq_getElem h1) (Array.getElem?_eq_getElem h2)).sortKey

/-- A list owned by a register, so register instructions change it in place. -/
def Bare (cells : Cells) (p : Nat) : Prop := ∃ c, cells[p]? = some c ∧ c.owner = .reg

/-- A list or map owned solely by field `k` of record `row`. -/
def FieldOwned (cells : Cells) (row k p : Nat) : Prop := ∃ c, cells[p]? = some c ∧ c.owner = .field row k

/-- A value in field `k` of record `row` is either shared or owned solely by that field. -/
def FieldVal (cells : Cells) (row k : Nat) (v : Val) : Prop :=
  Marked cells v ∨ ∃ p, v = .ref p ∧ FieldOwned cells row k p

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
  regOwn : ∀ f ∈ fs, ∀ r p c, f.Reads r p → cells[p]? = some c → c.owner = .reg ∨ c.owner = .shared

/-- What is in the fields of records shows the same, and is either shared or owned solely by its field. -/
def Fields (cells : Cells) (rows : Array (Array Val)) (plain : Array Row) : Prop :=
  rows.size = plain.size ∧ ∀ (n : Nat) vs row, rows[n]? = some vs → plain[n]? = some row →
    ShowsAll cells vs row.fields ∧ ∀ (k : Nat) v, vs[k]? = some v → FieldVal cells n k v

/-! ## Memory that changes -/

/-- Lists may become shared, and there may be more of them. -/
def Keeps (cells cells' : Cells) : Prop :=
  ∀ (q : Nat) c, cells[q]? = some c → ∃ c', cells'[q]? = some c' ∧ (c'.keys, c'.items) = (c.keys, c.items) ∧
    (c'.owner = c.owner ∨ c'.owner = .shared)

theorem Marked.keep (k : Keeps cells cells') (h : Marked cells v) : Marked cells' v := fun p e => by
  obtain ⟨c, hc, hm⟩ := h p e
  obtain ⟨c', hc', _, hm'⟩ := k _ _ hc
  exact ⟨c', hc', hm'.elim (·.trans hm) id⟩

theorem FieldVal.keep (k : Keeps cells cells') (h : FieldVal cells row col v) : FieldVal cells' row col v := by
  rcases h with h | ⟨p, rfl, c, hc, ho⟩
  · exact .inl (h.keep k)
  · obtain ⟨c', hc', _, hm'⟩ := k _ _ hc
    rcases hm' with hm' | hm'
    · exact .inr ⟨p, rfl, c', hc', hm'.trans ho⟩
    · exact .inl fun q e => by cases e; exact ⟨c', hc', hm'⟩

theorem Shows.keep (k : Keeps cells cells') (h : Shows cells v x) : Shows cells' v x := by
  induction h with
  | plain h => exact .plain h
  | opt hm _ ih => exact .opt (hm.keep k) ih
  | ref hc hp hs _ ih =>
    obtain ⟨c', hc', hi, _⟩ := k _ _ hc
    obtain ⟨h1, h2⟩ := Prod.mk.inj hi
    exact .ref hc' (h1 ▸ hp) (h2 ▸ hs) (h2 ▸ ih)
  | func hc hm hs _ ih =>
    obtain ⟨c', hc', hi, hm'⟩ := k _ _ hc
    obtain ⟨_, h2⟩ := Prod.mk.inj hi
    exact .func hc' (hm'.elim (·.trans hm) id) (h2 ▸ hs) (h2 ▸ ih)

theorem Fields.keep (k : Keeps cells cells') (h : Fields cells rows plain) : Fields cells' rows plain :=
  ⟨h.1, fun n vs row hv hr => have ⟨h1, h2⟩ := h.2 n vs row hv hr
    ⟨⟨h1.1, fun j v x hv hx => (h1.2 j v x hv hx).keep k⟩, fun col v hv => (h2 col v hv).keep k⟩⟩

theorem Shows.there (h : Shows cells (.ref p) x) : ∃ c, cells[p]? = some c := by
  cases h; exact ⟨_, by assumption⟩

theorem Bare.back (k : Keeps cells cells') (h : Bare cells' p) (hc : ∃ c, cells[p]? = some c) : Bare cells p := by
  obtain ⟨c, hc⟩ := hc
  obtain ⟨c', hc', _, hm⟩ := k _ _ hc
  obtain ⟨d, hd, hn⟩ := h
  rw [hc'] at hd; cases hd
  refine ⟨c, hc, ?_⟩
  rcases hm with hm | hm
  · exact hm.symm.trans hn
  · rw [hm] at hn; cases hn

theorem Frm.Same.there {f : Frm} (h : f.Same cells) (hr : f.Reads r p) : ∃ c, cells[p]? = some c := by
  obtain ⟨v, x, hv, _, hs⟩ := h.2 r hr.1
  rw [hr.2] at hv; cases hv
  exact hs.there

theorem Inv.keep (h : Inv cells fs) (k : Keeps cells cells')
    (hi : ∀ (q : Nat) c, cells'[q]? = some c → ∀ v ∈ c.items, Marked cells' v) : Inv cells' fs := by
  refine ⟨hi, fun f hf => ?_, fun f hf x y p hb hne hx hy => ?_, ?_, fun f hf r p c hr hc => ?_⟩
  · refine ⟨(h.same f hf).1, fun r hr => ?_⟩
    obtain ⟨v, x, hv, hx, hs⟩ := (h.same f hf).2 r hr
    exact ⟨v, x, hv, hx, hs.keep k⟩
  · exact h.alone f hf x y p (hb.back k ((h.same f hf).there hy)) hne hx hy
  · refine h.apart.imp_of_mem fun {f g} hf hg ha x y p hb => ⟨fun hx hy => ?_, fun hx hy => ?_⟩
    · exact (ha x y p (hb.back k ((h.same f hf).there hy))).1 hx hy
    · exact (ha x y p (hb.back k ((h.same g hg).there hy))).2 hx hy
  · obtain ⟨d, hd⟩ := (h.same f hf).there hr
    obtain ⟨d', hd', _, hm⟩ := k _ _ hd
    rw [hd'] at hc; cases hc
    rcases hm with hm | hm
    · exact hm ▸ h.regOwn f hf r p d hr hd
    · exact .inr hm

theorem keeps_share : Keeps cells (share cells v) := by
  intro q c hc
  unfold share
  split
  · next p =>
    by_cases e : p = q
    · exact ⟨{ c with owner := .shared }, by simp [Array.getElem?_modify, e, hc], rfl, .inr rfl⟩
    · exact ⟨c, by simp [Array.getElem?_modify, e, hc], rfl, .inl rfl⟩
  · exact ⟨c, hc, rfl, .inl rfl⟩

theorem share_marks (h : Shows cells v x) : Marked (share cells v) v := by
  intro p e
  cases h with
  | plain => cases e
  | opt h => exact h.keep keeps_share p e
  | func hc hm => cases e; exact ⟨_, hc, hm⟩
  | @ref q c _ _ hc =>
  cases e
  exact ⟨{ c with owner := .shared }, by simp [share, Array.getElem?_modify, hc], rfl⟩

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

/-- Register `r` now has the state `new`, and of the others some may be unset. -/
structure Becomes (st : States) (r : Nat) (new : RegState) (st' : States) : Prop where
  this : stateOf st' r ≠ .unset → stateOf st' r = new
  others : ∀ j, r ≠ j → stateOf st' j ≠ .unset → stateOf st' j = stateOf st j

theorem setState_becomes : Becomes st r new (setState st r new) := by
  refine ⟨fun h => ?_, fun j hne h => ?_⟩
  · by_cases hlt : r < st.size
    · simp [stateOf, setState, Array.getD_eq_getD_getElem?, hlt]
    · exact absurd (by simp [stateOf, setState, Array.getD, hlt]) h
  · simp only [stateOf, setState, Array.getD_eq_getD_getElem?, Array.getElem?_setIfInBounds, hne, ite_false,
      Array.getElem?_map] at h ⊢
    cases hj : st[j]? with
    | none => simp [hj] at h
    | some x =>
      simp only [hj, Option.map_some, Option.getD_some] at h ⊢
      split at h <;> simp_all

/-- Nothing is lent from a register that was just set. -/
theorem setState_lent (hne : r ≠ j) : stateOf (setState st r new) j ≠ .lent r := by
  intro h
  simp only [stateOf, setState, Array.getD_eq_getD_getElem?, Array.getElem?_setIfInBounds, hne, ite_false,
    Array.getElem?_map] at h
  cases hj : st[j]? with
  | none => simp [hj] at h
  | some x =>
    simp only [hj, Option.map_some, Option.getD_some] at h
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
  refine ⟨h.inside, fun f hf => ?_, fun f hf => ?_, List.pairwise_cons.mpr ⟨fun g hg x y p hb => ⟨fun hx hy => ?_, ?_⟩, hp.2⟩,
    fun f hf r p c hr hc => ?_⟩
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
  · rcases List.mem_cons.mp hf with e | hf
    · subst e; exact h.regOwn _ (.head _) r p c (reads hr) hc
    · exact h.regOwn f (.tail _ hf) r p c hr hc

/-- A register is set. When it gets a list without the mark, the others have to fit its new state. -/
theorem Inv.put (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hb : Becomes st r new st') (hx : Shows cells v x)
    (hr : r < regs.size)
    (hown : ∀ p c, v = .ref p → cells[p]? = some c → c.owner = .reg ∨ c.owner = .shared)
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
    fun hy hz => ?_⟩, hp.2⟩, fun f hf j p c hj hc => ?_⟩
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
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      by_cases ej : r = j
      · subst ej; exact hown p c (this hj) hc
      · exact h.regOwn _ (.head _) j p c (before ej (other ej hj)) hc
    · exact h.regOwn f (.tail _ hf) j p c hj hc

/-- A register gets a number, or a list with the mark. -/
theorem Inv.putMarked (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hx : Shows cells v x) (hr : r < regs.size)
    (hv : Marked cells v) :
    Inv cells (⟨setState st r new, regs.setIfInBounds r v, vals.setIfInBounds r x⟩ :: fs) :=
  h.put setState_becomes hx hr (fun p c e hc => by
    obtain ⟨d, hd, hm⟩ := hv p (e ▸ rfl)
    rw [hc] at hd; cases hd; exact .inr hm) fun p e ⟨c, hc, hn⟩ => by
    obtain ⟨d, hd, hm⟩ := hv p (e ▸ rfl)
    rw [hc] at hd; cases hd; rw [hn] at hm; cases hm

theorem keeps_push : Keeps cells (cells.push c') := fun q c hc =>
  ⟨c, by rw [Array.getElem?_push_lt (Array.getElem?_eq_some_iff.mp hc).1]
         exact congrArg some (Array.getElem?_eq_some_iff.mp hc).2, rfl, .inl rfl⟩

/-- A register gets a number, and what the check knows of it stays. -/
theorem Inv.putPlain (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hx : x.isPlain = true) (hr : r < regs.size) :
    Inv cells (⟨st, regs.setIfInBounds r (.plain x), vals.setIfInBounds r x⟩ :: fs) :=
  h.put (new := stateOf st r) ⟨fun _ => rfl, fun _ _ _ => rfl⟩ (.plain hx) hr (fun _ _ e => by cases e) fun _ e => by cases e

/-- A register gets a new list or map: an empty one, or a copy. -/
theorem Inv.fresh (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hi : ∀ v ∈ ys, Marked cells v) (hp : x.parts = some (keys, xs))
    (hx : ShowsAll cells ys xs) (hr : r < regs.size) :
    Inv (cells.push ⟨.reg, keys, ys⟩) (⟨setState st r .owned, regs.setIfInBounds r (.ref cells.size),
      vals.setIfInBounds r x⟩ :: fs) := by
  have k : Keeps cells (cells.push ⟨.reg, keys, ys⟩) := keeps_push
  have nobody : ∀ f ∈ Frm.mk st regs vals :: fs, ∀ y, ¬ f.Reads y cells.size := fun f hf y hy => by
    obtain ⟨c, hc⟩ := (h.same f hf).there hy
    simp at hc
  refine (h.keep k fun q c hc v hv => ?_).put setState_becomes ?_ hr (fun p c e hc => by
    cases e; simp at hc; subst hc; exact .inl rfl) fun p e _ => ?_
  · rw [Array.getElem?_push] at hc
    split at hc
    · cases hc; exact (hi v hv).keep k
    · exact (h.inside q c hc v hv).keep k
  · exact .ref (c := ⟨.reg, keys, ys⟩) (by simp) hp hx.1 fun j v x hv hx' => (hx.2 j v x hv hx').keep k
  · cases e
    have before : ∀ y, r ≠ y → ¬ Frm.Reads ⟨setState st r .owned, regs, vals⟩ y cells.size := fun y hne hy =>
      nobody _ (.head _) y ⟨setState_becomes.others y hne hy.1 ▸ hy.1, hy.2⟩
    exact ⟨fun y hne hy => absurd hy.reads (before y hne), fun _ => before,
      fun g hg => ⟨fun y hy => absurd hy.reads (nobody g (.tail _ hg) y), fun _ => nobody g (.tail _ hg)⟩⟩

theorem keeps_shares {vs : List Val} : ∀ {cells : Cells}, Keeps cells (vs.foldl share cells) := by
  induction vs with
  | nil => exact fun q c hc => ⟨c, hc, rfl, .inl rfl⟩
  | cons v vs ih =>
    intro cells q c hc
    obtain ⟨d, hd, e, hm⟩ := keeps_share (v := v) q c hc
    obtain ⟨d', hd', e', hm'⟩ := ih q d hd
    exact ⟨d', hd', e'.trans e, hm'.elim (fun h1 => hm.elim (fun h2 => .inl (h1.trans h2)) (fun h2 => .inr (h1.trans h2))) .inr⟩

theorem size_shares {vs : List Val} : ∀ {cells : Cells}, (vs.foldl share cells).size = cells.size := by
  induction vs with
  | nil => exact rfl
  | cons v vs ih => exact ih.trans (by unfold share; split <;> simp)

theorem Keeps.trans (k : Keeps a b) (k' : Keeps b c) : Keeps a c := fun q c hc => by
  obtain ⟨d, hd, e, hm⟩ := k q c hc
  obtain ⟨d', hd', e', hm'⟩ := k' q d hd
  exact ⟨d', hd', e'.trans e, hm'.elim (fun h1 => hm.elim (fun h2 => .inl (h1.trans h2)) (fun h2 => .inr (h1.trans h2))) .inr⟩

theorem Inv.shares {vs : List Val} : ∀ {cells : Cells}, Inv cells fs → Inv (vs.foldl Share.share cells) fs := by
  induction vs with
  | nil => exact id
  | cons v vs ih => exact fun h => ih h.share

theorem shares_mark {vs : List Val} : ∀ {cells : Cells}, (∀ v ∈ vs, ∃ x, Shows cells v x) →
    ∀ v ∈ vs, Marked (vs.foldl share cells) v := by
  induction vs with
  | nil => exact fun _ _ h => by cases h
  | cons w vs ih =>
    intro cells h v hv
    rcases List.mem_cons.mp hv with rfl | hv
    · obtain ⟨x, hx⟩ := h v (.head _)
      show Marked (vs.foldl share (share cells v)) v
      exact (share_marks hx).keep keeps_shares
    · exact ih (fun v hv => have ⟨x, hx⟩ := h v (.tail _ hv); ⟨x, hx.keep keeps_share⟩) v hv

/-- A cell that is not shared cannot be held by any `Marked` value. -/
theorem not_shared_other (hb : ∃ c, cells[p]? = some c ∧ c.owner ≠ .shared) (h : Marked cells v) : v.list? ≠ some p := fun e => by
  obtain ⟨d, hd, hm⟩ := h p e
  obtain ⟨d', hd', hn⟩ := hb
  rw [hd] at hd'; cases hd'; exact hn hm

theorem marked_other (hb : Bare cells p) (h : Marked cells v) : v.list? ≠ some p :=
  not_shared_other (let ⟨c, hc, ho⟩ := hb; ⟨c, hc, ho ▸ by decide⟩) h

theorem marked_ne (hb : Bare cells p) (h : Marked cells v) : v ≠ .ref p := fun e => marked_other hb h (e ▸ rfl)

theorem not_shared_ne (hb : ∃ c, cells[p]? = some c ∧ c.owner ≠ .shared) (h : Marked cells v) : v ≠ .ref p :=
  fun e => not_shared_other hb h (e ▸ rfl)

theorem Marked.other_unshared (hb : ∃ c, cells[p]? = some c ∧ c.owner ≠ .shared) (h : Marked cells v) :
    Marked (cells.setIfInBounds p new) v := fun q e => by
  have hne : p ≠ q := fun e' => not_shared_other hb h (e' ▸ e)
  simpa only [Array.getElem?_setIfInBounds, hne, ite_false] using h q e

theorem Marked.other (hb : Bare cells p) (h : Marked cells v) : Marked (cells.setIfInBounds p new) v :=
  h.other_unshared (let ⟨c, hc, ho⟩ := hb; ⟨c, hc, ho ▸ by decide⟩)

/-- Of a non-shared cell that changes in place, nothing else that holds only marked lists can tell. -/
theorem Shows.other_unshared (hi : ∀ (q : Nat) c, cells[q]? = some c → ∀ v ∈ c.items, Marked cells v)
    (hb : ∃ c, cells[p]? = some c ∧ c.owner ≠ .shared) (h : Shows cells v x) (hne : v ≠ .ref p) :
    Shows (cells.setIfInBounds p new) v x := by
  induction h with
  | plain h => exact .plain h
  | opt hm _ ih => exact .opt (hm.other_unshared hb) (ih (not_shared_ne hb hm))
  | @ref q c x xs hc hp hs _ ih =>
    have e : p ≠ q := fun e => hne (e ▸ rfl)
    exact .ref (c := c) (by simpa only [Array.getElem?_setIfInBounds, e, ite_false] using hc) hp hs
      fun j v x hv hx => ih j v x hv hx (not_shared_ne hb (hi q c hc v (Array.mem_of_getElem? hv)))
  | @func q c xs k hc hm hs _ ih =>
    have e : p ≠ q := fun e => not_shared_other hb (v := .func k q) (fun _ e' => by cases e'; exact ⟨c, hc, hm⟩) (e ▸ rfl)
    exact .func (c := c) (by simpa only [Array.getElem?_setIfInBounds, e, ite_false] using hc) hm hs
      fun j v x hv hx => ih j v x hv hx (not_shared_ne hb (hi q c hc v (Array.mem_of_getElem? hv)))

theorem Shows.other (hi : ∀ (q : Nat) c, cells[q]? = some c → ∀ v ∈ c.items, Marked cells v) (hb : Bare cells p)
    (h : Shows cells v x) (hne : v ≠ .ref p) : Shows (cells.setIfInBounds p new) v x :=
  h.other_unshared hi (let ⟨c, hc, ho⟩ := hb; ⟨c, hc, ho ▸ by decide⟩) hne

theorem fieldVal_ne_bare (hb : Bare cells p) (h : FieldVal cells row col v) : v ≠ .ref p := fun e => by
  subst e
  rcases h with hm | ⟨q, hq, c, hc, ho⟩
  · exact marked_ne hb hm rfl
  · cases hq
    obtain ⟨d, hd, hreg⟩ := hb
    rw [hc] at hd; cases hd; rw [ho] at hreg; cases hreg

theorem FieldVal.other (hb : Bare cells p) (h : FieldVal cells row col v) :
    FieldVal (cells.setIfInBounds p new) row col v := by
  rcases h with hm | ⟨q, rfl, c, hc, ho⟩
  · exact .inl (hm.other hb)
  · have hne : p ≠ q := fun e => by
      subst e; obtain ⟨d, hd, hreg⟩ := hb; rw [hc] at hd; cases hd; rw [ho] at hreg; cases hreg
    exact .inr ⟨q, rfl, c, by simpa only [Array.getElem?_setIfInBounds, hne, ite_false] using hc, ho⟩

theorem Fields.other (hi : ∀ (q : Nat) c, cells[q]? = some c → ∀ v ∈ c.items, Marked cells v) (hb : Bare cells p)
    (h : Fields cells rows plain) : Fields (cells.setIfInBounds p new) rows plain :=
  ⟨h.1, fun n vs row hv hr => have ⟨h1, h2⟩ := h.2 n vs row hv hr
    ⟨⟨h1.1, fun j v x hv hx => (h1.2 j v x hv hx).other hi hb (fieldVal_ne_bare hb (h2 j v hv))⟩,
      fun col v hv => (h2 col v hv).other hb⟩⟩

/-- The owner changes its list in place. -/
theorem Inv.change (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (ho : Frm.Owns ⟨st, regs, vals⟩ r p)
    (hc : cells[p]? = some c) (hn : c.owner = .reg) (hi : ∀ v ∈ ys, Marked cells v) (he : x.parts = some (keys, xs))
    (hx : ShowsAll cells ys xs) :
    Inv (cells.setIfInBounds p { c with keys, items := ys }) (⟨setState st r .owned, regs.setIfInBounds r (.ref p),
      vals.setIfInBounds r x⟩ :: fs) := by
  have hb : Bare cells p := ⟨c, hc, hn⟩
  have hlt := (Array.getElem?_eq_some_iff.mp hc).1
  have hr : r < regs.size := (Array.getElem?_eq_some_iff.mp ho.2).1
  have hbec := setState_becomes (st := st) (r := r) (new := .owned)
  have hp := List.pairwise_cons.mp h.apart
  have hs := h.same _ (.head _)
  -- Nobody else can read it once the register is set again.
  have here : ∀ y, r ≠ y → ¬ Frm.Reads ⟨setState st r .owned, regs, vals⟩ y p := fun y hne hy => by
    have e := hbec.others y hne hy.1
    exact setState_lent hne (e.trans (h.alone _ (.head _) r y p hb hne ho ⟨e ▸ hy.1, hy.2⟩))
  have below : ∀ g ∈ fs, ∀ y, ¬ g.Reads y p := fun g hg y => (hp.1 g hg r y p hb).2 ho
  have bare : ∀ {q}, Bare (cells.setIfInBounds p { c with keys, items := ys }) q → Bare cells q := fun {q} hq => by
    by_cases e : p = q
    · exact e ▸ hb
    · simpa only [Bare, Array.getElem?_setIfInBounds, e, ite_false] using hq
  -- First all but `r`, which the check doesn't know for a moment.
  have h1 : Inv (cells.setIfInBounds p { c with keys, items := ys }) (⟨setState st r .unset, regs, vals⟩ :: fs) := by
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
          exact setState_lent e (e'.trans (h.alone _ (.head _) r y p hb e ho ⟨e' ▸ hy.1, hy.2⟩))
      · exact below f hf y hy
    refine ⟨fun q d hd v hv => ?_, fun f hf => ⟨(h0.same f hf).1, fun j hj => ?_⟩,
      fun f hf x y q hq => h0.alone f hf x y q (bare hq), h0.apart.imp fun ha x y q hq => ha x y q (bare hq),
      fun f hf j q d hj hd => ?_⟩
    · rw [Array.getElem?_setIfInBounds] at hd
      split at hd
      · cases hd; exact (hi v hv).other hb
      · exact (h.inside q d hd v hv).other hb
    · obtain ⟨v, x, hv, hx, hs⟩ := (h0.same f hf).2 j hj
      exact ⟨v, x, hv, hx, hs.other h.inside hb fun e => nobody f hf j ⟨hj, e ▸ hv⟩⟩
    · by_cases e : p = q
      · subst e; exact absurd hj (nobody f hf j)
      · rw [Array.getElem?_setIfInBounds, ite_eq_right e] at hd
        exact h0.regOwn f hf j q d hj hd
  refine h1.put (new := .owned) ⟨hbec.this, fun j hne hj => ?_⟩ ?_ hr (fun q d e hd => by
    cases e; simp [hlt] at hd; subst hd; exact .inl hn) fun q e _ => ?_
  · have hu := setState_becomes (st := st) (r := r) (new := .unset)
    have e := hbec.others j hne hj
    simp only [stateOf, setState, Array.getD_eq_getD_getElem?, Array.getElem?_setIfInBounds, hne, ite_false]
  · refine .ref (c := { c with keys, items := ys }) (by simp [hlt]) he hx.1 fun j v x hv hx' => ?_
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

/-- What a call does: the new function gets the inputs, and the caller keeps what is before `a`. Before the `count` inputs from `b` on
comes what a function that is a value took along, which has the mark. -/
theorem Inv.call {g : Func} (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hb : a < b) (hn : g.inputs.toNat = along.size + count)
    (hgive : ∀ j, j < count → mayGive a (g.lent.getD (along.size + j) false) (stateOf st (b + j)) = true)
    (hv : (regs.extract b (b + count)).size = count)
    (hm : ∀ v ∈ along, Marked cells v) (hx : ShowsAll cells along xs) :
    Inv cells (⟨g.entry, fill (along ++ regs.extract b (b + count)) g.regs.size,
        Drip.fill (xs ++ vals.extract b (b + count)) g.regs.size⟩ ::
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
  have input : ∀ {r p}, Bare cells p → Frm.Reads ⟨g.entry, fill (along ++ regs.extract b (b + count)) g.regs.size,
        Drip.fill (xs ++ vals.extract b (b + count)) g.regs.size⟩ r p →
      ∃ j, r = along.size + j ∧ Frm.Reads ⟨st, regs, vals⟩ (b + j) p ∧
      mayGive a (g.lent.getD r false) (stateOf st (b + j)) = true ∧
      stateOf g.entry r = if g.lent.getD r false then .lentInput else .owned := fun {r p} hbare hr => by
    obtain ⟨hlt, e⟩ := entry_input hr.1
    have hv := fill_get hr.2
    rw [Array.getElem?_append] at hv
    split at hv
    · exact absurd rfl (marked_ne hbare (hm _ (Array.mem_of_getElem? hv)))
    · next h1 =>
      obtain ⟨j, rfl⟩ : ∃ j, r = along.size + j := ⟨r - along.size, by omega⟩
      rw [Nat.add_sub_cancel_left] at hv
      have hg := hgive j (by omega)
      refine ⟨j, rfl, ⟨fun e => ?_, get_extract hv⟩, hg, e⟩
      dsimp only at e
      rw [e] at hg
      cases hg
  have owned : ∀ {r p}, Bare cells p → Frm.Owns ⟨g.entry, fill (along ++ regs.extract b (b + count)) g.regs.size,
        Drip.fill (xs ++ vals.extract b (b + count)) g.regs.size⟩ r p →
      ∃ j, r = along.size + j ∧ Frm.Owns ⟨st, regs, vals⟩ (b + j) p := fun {r p} hbare hr => by
    obtain ⟨j, e, h1, h2, h3⟩ := input hbare hr.reads
    have e' := h3.symm.trans hr.1
    split at e'
    · cases e'
    · next hl => exact ⟨j, e, give_owned (by simpa [hl] using h2), h1.2⟩
  have lentIn : ∀ {r j}, stateOf g.entry r = (if g.lent.getD r false then .lentInput else .owned) →
      mayGive a (g.lent.getD r false) (stateOf st (b + j)) = true →
      stateOf st (b + j) ≠ .owned → stateOf g.entry r = .lentInput := fun {r j} e hg hn => by
    cases hl : g.lent.getD r false with
    | true => rw [e, hl]; rfl
    | false => rw [hl] at hg; exact absurd (give_owned hg) hn
  refine ⟨h.inside, fun f hf => ?_, fun f hf => ?_, List.pairwise_cons.mpr ⟨fun k hk x y p hb => ?_,
    List.pairwise_cons.mpr ⟨fun k hk x y p hb => ?_, hp.2⟩⟩, fun f hf r p c hr hc => ?_⟩
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      have hv' : (vals.extract b (b + count)).size = count := by
        rw [Array.size_extract] at hv ⊢; omega
      refine ⟨by simp only [fill, Drip.fill, Array.size_append, Array.size_replicate, hv, hv', hx.1], fun r hr => ?_⟩
      obtain ⟨hlt, _⟩ := entry_input hr
      by_cases h1 : r < along.size
      · have h2 : r < xs.size := hx.1 ▸ h1
        refine ⟨_, _, ?_, ?_, hx.2 r _ _ (Array.getElem?_eq_getElem h1) (Array.getElem?_eq_getElem h2)⟩
        · rw [fill, Array.getElem?_append_left (by rw [Array.size_append]; omega), Array.getElem?_append_left h1, Array.getElem?_eq_getElem h1]
        · rw [Drip.fill, Array.getElem?_append_left (by rw [Array.size_append]; omega), Array.getElem?_append_left h2, Array.getElem?_eq_getElem h2]
      · obtain ⟨j, rfl⟩ : ∃ j, r = along.size + j := ⟨r - along.size, by omega⟩
        have hj : j < count := by omega
        have hg := hgive j hj
        obtain ⟨v, x, hv1, hx1, hsh⟩ := hs.2 (b + j) (fun e => by dsimp only at e; rw [e] at hg; cases hg)
        dsimp only at hv1 hx1
        have hn : j < min (b + count) regs.size - b := by rw [Array.size_extract] at hv; omega
        have hn' : j < min (b + count) vals.size - b := by omega
        have h3 : along.size + j < along.size + count := by omega
        refine ⟨v, x, ?_, ?_, hsh⟩
        · simp only [fill, Array.getElem?_append, Array.size_append, hv, h3, h1, ite_true, ite_false, Nat.add_sub_cancel_left]
          rw [Array.getElem?_extract, ite_eq_left hn, hv1]
        · simp only [Drip.fill, Array.getElem?_append, Array.size_append, hv', ← hx.1, h3, h1, ite_true, ite_false, Nat.add_sub_cancel_left]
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
      intro x y p hbare hne hx hy
      obtain ⟨j, e1, h1, h2, _⟩ := input hbare hy
      obtain ⟨k, e2, h3⟩ := owned hbare hx
      have e := h.alone _ (.head _) _ _ p hbare (by omega) h3 h1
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
        obtain ⟨j, _, h2, h3, h4⟩ := input hb hy
        have e := h.alone _ (.head _) x _ p hb (by omega) ⟨e1.symm.trans hx.1, h1.2⟩ h2
        exact lentIn h4 h3 (by dsimp only at e; rw [e]; simp)
      · obtain ⟨hlt, h1, _, h2⟩ := kept hy
        obtain ⟨j, _, h3⟩ := owned hb hx
        have := h2 _ (h.alone _ (.head _) _ y p hb (by omega) h3 h1)
        omega
    · refine ⟨fun hx hy => ?_, fun hx hy => have ⟨_, _, h3⟩ := owned hb hx; (hp.1 k hk _ y p hb).2 h3 hy⟩
      obtain ⟨j, _, h2, h3, h4⟩ := input hb hy
      have e := (hp.1 k hk x _ p hb).1 hx h2
      exact lentIn h4 h3 (by dsimp only at e; rw [e]; simp)
  · refine ⟨fun hx hy => ?_, fun hx hy => ?_⟩
    · obtain ⟨_, h1, e1, _⟩ := kept hy
      exact e1.trans ((hp.1 k hk x y p hb).1 hx h1)
    · obtain ⟨_, h1, e1, _⟩ := kept hx.reads
      exact (hp.1 k hk x y p hb).2 ⟨e1.symm.trans hx.1, h1.2⟩ hy
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      obtain ⟨hlt, _⟩ := entry_input hr.1
      have hv' := fill_get hr.2
      rw [Array.getElem?_append] at hv'
      split at hv'
      · obtain ⟨d, hd, hsh⟩ := hm _ (Array.mem_of_getElem? hv') p rfl
        rw [hc] at hd; cases hd; exact .inr hsh
      · next h1 =>
        obtain ⟨j, rfl⟩ : ∃ j, r = along.size + j := ⟨r - along.size, by omega⟩
        rw [Nat.add_sub_cancel_left] at hv'
        have hg := hgive j (by omega)
        exact h.regOwn _ (.head _) (b + j) p c ⟨(fun e => by dsimp only at e; rw [e] at hg; cases hg), get_extract hv'⟩ hc
    · rcases List.mem_cons.mp hf with e | hf
      · subst e
        obtain ⟨_, h1, _, _⟩ := kept hr
        exact h.regOwn _ (.head _) r p c h1 hc
      · exact h.regOwn f (.tail _ hf) r p c hr hc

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
    fun hx hy => ?_⟩, hq.2⟩, fun f hf r p c hr hc => ?_⟩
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
  · rcases List.mem_cons.mp hf with e | hf
    · subst e
      rcases was hr with ⟨_, h1, _⟩ | ⟨_, h1⟩
      · exact h.regOwn _ (.tail _ (.head _)) r p c h1 hc
      · exact h.regOwn _ (.head _) _ p c h1.reads hc
    · exact h.regOwn f (.tail _ (.tail _ hf)) r p c hr hc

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
  o.func = s.func ∧ o.pc = s.pc ∧ o.depth = s.depth ∧ o.steps = s.steps ∧ s.quiet = false ∧ m.checkFunc s.func = true ∧
  ∃ st fs, (m.known s.func)[s.pc]? = some (some st) ∧ Inv o.cells (⟨st, o.regs, s.regs⟩ :: fs) ∧
    Waits m s.func.results o.stack s.stack fs ∧ Fields o.cells o.rows s.world.rows

/-- Both go on with `P`, or both end in the same way. The proof of `Run` already says that it's never `wrong`. -/
def Both (P : α → β → Prop) : Run α → Drip.Run β → Prop
  | .error .leftOut, _ => True
  | _, .error .wrong => True
  | .ok a, .ok b => P a b
  | .error (.bug b), .error (.bug c) => b = c
  | .error (.done vs cells rows), .error (.done xs w) => ShowsAll cells vs xs ∧ Fields cells rows w.rows
  | _, _ => False

theorem Both.wrong {P : α → β → Prop} {x : Run α} : Both P x (.error .wrong) := by
  cases x with
  | ok => trivial
  | error e => cases e <;> trivial

theorem Both.bug {P : α → β → Prop} : Both P (.error (.bug b)) (.error (.bug b)) := rfl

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

theorem Shows.isThere (h : Shows cells v x) : x.isThere = true := by
  cases h with
  | plain h => cases x <;> first | rfl | cases h
  | opt => rfl
  | func => rfl
  | ref _ h => cases x <;> first | rfl | cases h

/-- What isn't plain here isn't plain in `Run` either. -/
theorem same_read {f : Value → Option α} {y : Option Value → Drip.Run α}
    (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r = true)
    (hy : ∀ x, y (some x) = match f x with | some a => .ok a | none => .error .wrong)
    (hf : ∀ x, x.isPlain = false → f x = none) : Both (· = ·) (o.plain r f) (y s.regs[r]?) := by
  obtain ⟨v, x, hv, hx, hs⟩ := h.2 _ (isSet_iff.mp hr)
  dsimp only at hv hx
  rw [hx, hy]
  cases hs with
  | plain =>
    simp only [State.plain, hv]
    cases f x with
    | none => exact .wrong
    | some => exact rfl
  | opt => rw [hf _ rfl]; exact .wrong
  | func => rw [hf (.func _ _) rfl]; exact .wrong
  | ref _ hp => rw [hf x (by cases x <;> first | rfl | cases hp)]; exact .wrong

/-- For each reader: what it takes is plain. -/
local macro "reads" h:term:max hr:term:max y:term : tactic => `(tactic|
  exact same_read (y := $y) $h $hr (fun x => by cases x <;> rfl) (fun x => by cases x <;> first | exact fun _ => rfl | nofun))

theorem same_int (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r = true) :
    Both (· = ·) (o.int r) (s.int r) := by
  reads h hr (fun | some (.int n) => .ok n | _ => Drip.wrong)

theorem same_num (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r = true) :
    Both (· = ·) (o.num r) (s.num r) := by
  reads h hr (fun | some (.num n) => .ok n | _ => Drip.wrong)

theorem same_bool (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r = true) :
    Both (· = ·) (o.bool r) (s.bool r) := by
  reads h hr (fun | some (.bool n) => .ok n | _ => Drip.wrong)

theorem same_text (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r = true) :
    Both (· = ·) (o.text r) (s.text r) := by
  reads h hr (fun | some (.text n) => .ok n | _ => Drip.wrong)

theorem same_record (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r = true) :
    Both (· = ·) (o.record r) (s.record r) := by
  reads h hr (fun | some (.record n) => .ok n | _ => Drip.wrong)

theorem same_key (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r = true) :
    Both (· = ·) (o.key r) (s.key r) := by
  reads h hr (fun x => match x.bind Value.key? with | some k => .ok k | none => Drip.wrong)

theorem same_pair (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hb : isSet st b = true) (hc : isSet st c = true) :
    Both (· = ·) (o.pair b c) (s.pair b c) := by
  obtain ⟨v, x, hv, hx, hs⟩ := h.2 _ (isSet_iff.mp hb)
  obtain ⟨w, y, hw, hy, ht⟩ := h.2 _ (isSet_iff.mp hc)
  dsimp only at hv hx hw hy
  unfold State.pair Drip.State.pair
  rw [hv, hx, hw, hy]
  cases hs with
  | plain h => cases ht with
    | plain h' => cases x <;> cases y <;> first | exact rfl | exact .wrong
    | opt => cases x <;> exact .wrong
    | func => cases x <;> exact .wrong
    | ref _ hp => cases y <;> first | cases hp | (cases x <;> exact .wrong)
  | opt => exact .wrong
  | func => exact .wrong
  | ref _ hp => cases x <;> first | cases hp | exact .wrong

theorem same_get (h : Frm.Same cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r = true) :
    Both (fun v x => o.regs[r]? = some v ∧ s.regs[r]? = some x ∧ Shows cells v x) (o.get r) (s.get r) := by
  obtain ⟨v, x, hv, hx, hs⟩ := h.2 _ (isSet_iff.mp hr)
  dsimp only at hv hx
  simpa [State.get, Drip.State.get, hv, hx, hs.isThere, Both] using hs

theorem same_list (h : Frm.Same o.cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r = true) :
    Both (fun v xs => o.regs[r]? = some (.ref v.1) ∧ o.cells[v.1]? = some v.2 ∧ v.2.keys = none ∧
      ShowsAll o.cells v.2.items xs) (o.list r) (s.list r) := by
  obtain ⟨v, x, hv, hx, hs⟩ := h.2 _ (isSet_iff.mp hr)
  dsimp only at hv hx
  unfold State.list Drip.State.list
  rw [hv, hx]
  cases hs with
  | plain h => cases x <;> first | exact .wrong | cases h
  | opt => exact .wrong
  | func => exact .wrong
  | ref hc hp hsize hi =>
    cases x <;> first | cases hp | skip
    · next xs =>
      obtain ⟨e, e'⟩ := Prod.mk.inj (Option.some.inj hp)
      subst e'
      simp only [hc]
      exact ⟨rfl, hc, e.symm, hsize, hi⟩
    · exact .wrong

theorem same_map (h : Frm.Same o.cells ⟨st, o.regs, s.regs⟩) (hr : isSet st r = true) :
    Both (fun v xs => o.regs[r]? = some (.ref v.1) ∧ s.regs[r]? = some (.map xs) ∧
      o.cells[v.1]? = some v.2.1 ∧ v.2.2 = xs.map (·.1) ∧ ShowsAll o.cells v.2.1.items (xs.map (·.2)))
      (o.map r) (s.map r) := by
  obtain ⟨v, x, hv, hx, hs⟩ := h.2 _ (isSet_iff.mp hr)
  dsimp only at hv hx
  unfold State.map State.list Drip.State.map
  rw [hv, hx]
  cases hs with
  | plain h => cases x <;> first | exact .wrong | cases h
  | opt => exact .wrong
  | func => exact .wrong
  | ref hc hp hsize hi =>
    cases x <;> first | cases hp | skip
    · exact .wrong
    · next xs =>
      obtain ⟨e, e'⟩ := Prod.mk.inj (Option.some.inj hp)
      subst e'
      simp only [hc, bind, Except.bind, ← e]
      exact ⟨rfl, rfl, hc, rfl, hsize, hi⟩

theorem same_need {x : Option α} : Both (· = ·) (lift (Drip.need x)) (Drip.need x) := by
  cases x with
  | none => exact .wrong
  | some => exact rfl

theorem ok_bind {a : α} {f : α → Except ε β} : (Except.ok a >>= f) = f a := rfl

theorem same_whole : Both (· = ·) (lift (Drip.whole n)) (Drip.whole n) := by
  unfold Drip.whole; dsimp only; split <;> exact rfl

theorem same_sum (h : Shows cells v x) (h' : Shows cells v' x') :
    Both (fun v x => Shows cells v x ∧ Marked cells v) (sum v v' less) (Drip.sum x x' less) := by
  cases h with
  | plain =>
    cases h' with
    | plain =>
      cases x <;> cases x' <;> first
        | exact .wrong
        | exact ⟨.plain rfl, fun _ e => by cases e⟩
        | (dsimp only [sum, Drip.sum]
           generalize (if less then _ else _ : Int) = n
           unfold Drip.whole
           dsimp only
           split <;> first | exact ⟨.plain rfl, fun _ e => by cases e⟩ | exact rfl)
    | ref _ hp => cases x <;> cases x' <;> first | exact .wrong | cases hp
    | _ => cases x <;> exact .wrong
  | ref _ hp => cases x <;> first | exact .wrong | cases hp
  | _ => exact .wrong

theorem same_floor : Both (· = ·) (lift (Drip.floor x)) (Drip.floor x) := by
  unfold Drip.floor; dsimp only; split <;> exact rfl

theorem same_foldl {R : Val → Value → Prop} {f : α → Val → Run α} {g : α → Value → Drip.Run α}
    (hf : ∀ a v x, R v x → Both (· = ·) (f a v) (g a x)) : ∀ {vs : List Val} {xs : List Value} {a : α}, vs.length = xs.length →
    (∀ (j : Nat) v x, vs[j]? = some v → xs[j]? = some x → R v x) → Both (· = ·) (vs.foldlM f a) (xs.foldlM g a)
  | [], [], _, _, _ => rfl
  | v :: vs, x :: xs, a, hl, h => by
    rw [List.foldlM_cons, List.foldlM_cons]
    refine (hf a v x (h 0 v x rfl rfl)).bind fun _ _ e => ?_
    subst e
    exact same_foldl hf (by simpa using hl) fun j v x hv hx => h (j + 1) v x hv hx

theorem same_texts : ∀ {vs : List Val} {xs : List Value}, vs.length = xs.length →
    (∀ (j : Nat) v x, vs[j]? = some v → xs[j]? = some x → Shows cells v x) →
    Both (· = ·) (vs.mapM fun | .plain (.text t) => .ok t | _ => (.error .wrong : Run String))
      (xs.mapM fun | .text t => .ok t | _ => (Drip.wrong : Drip.Run String))
  | [], [], _, _ => rfl
  | v :: vs, x :: xs, hl, h => by
    rw [List.mapM_cons, List.mapM_cons]
    refine Both.bind (P := (· = ·)) ?_ fun _ _ e => ?_
    · cases h 0 v x rfl rfl with
      | plain h => cases x <;> first | exact rfl | exact .wrong
      | opt => exact .wrong
      | func => exact .wrong
      | ref _ hp => cases x <;> first | exact .wrong | cases hp
    · subst e
      refine (same_texts (by simpa using hl) fun j v x hv hx => h (j + 1) v x hv hx).bind fun _ _ e => ?_
      subst e
      exact rfl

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
    (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hw : Waits m func.results stack stack' fs) (hr : Fields cells rows w.rows) :
    Together m ⟨func, pc, regs, stack, depth, steps, cells, rows⟩ ⟨func, pc, vals, stack', depth, steps, w, places, false⟩ := by
  unfold fits at hk
  split at hk
  · next old e =>
    refine ⟨rfl, rfl, rfl, rfl, rfl, hf, old, fs, e, h.forget (fun r hr => ⟨?_, rfl⟩) rfl, hw, hr⟩
    have hlt : r < old.size := Decidable.byContradiction fun hn => hr (by simp [stateOf, Array.getD, hn])
    have := all_true hk r hlt
    simp only [Bool.or_eq_true, beq_iff_eq] at this
    exact this.resolve_left hr
  · cases hk

theorem put_both {func : Func} {a : Nat} (hsize : regs.size = vals.size) {P : Prop} (h : a < regs.size → P) :
    Both (fun o s => o = ⟨func, pc + 1, regs.setIfInBounds a v, stack, depth, steps, cells, rows⟩ ∧
        s = ⟨func, pc + 1, vals.setIfInBounds a x, stack', depth, steps, w, places, false⟩ ∧ P)
      (State.put ⟨func, pc, regs, stack, depth, steps, cells, rows⟩ a v)
      (Drip.State.put ⟨func, pc, vals, stack', depth, steps, w, places, false⟩ a x) := by
  unfold State.put Drip.State.put
  by_cases hlt : a < regs.size
  · simp only [hlt, hsize ▸ hlt, ite_true]
    exact ⟨rfl, rfl, h hlt⟩
  · simp only [hsize ▸ hlt, ite_false]
    exact .wrong

/-- Sets a register in both. -/
theorem same_put {func : Func} {a : Nat} (hf : m.checkFunc func = true) (hk : fits (m.known func) (pc + 1) st' = true)
    (hw : Waits m func.results stack stack' fs) (hr : Fields cells rows w.rows) (hsize : regs.size = vals.size)
    (h : a < regs.size → Inv cells (⟨st', regs.setIfInBounds a v, vals.setIfInBounds a x⟩ :: fs)) :
    Both (Together m) (State.put ⟨func, pc, regs, stack, depth, steps, cells, rows⟩ a v)
      (Drip.State.put ⟨func, pc, vals, stack', depth, steps, w, places, false⟩ a x) := by
  unfold State.put Drip.State.put
  by_cases hlt : a < regs.size
  · simp only [hlt, hsize ▸ hlt, ite_true]
    exact goOn hf hk (h hlt) hw hr
  · simp only [hsize ▸ hlt, ite_false]
    exact .wrong

theorem same_set {func : Func} {a : Nat} (hf : m.checkFunc func = true)
    (hk : fits (m.known func) (pc + 1) (setState st a .owned) = true) (hw : Waits m func.results stack stack' fs)
    (hr : Fields cells rows w.rows) (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hx : x.isPlain = true) :
    Both (Together m) (State.set ⟨func, pc, regs, stack, depth, steps, cells, rows⟩ a x)
      (Drip.State.put ⟨func, pc, vals, stack', depth, steps, w, places, false⟩ a x) :=
  same_put hf hk hw hr (h.same _ (.head _)).1 fun hlt => h.putMarked (.plain hx) hlt fun _ e => by cases e

/-- Changes a list or map in both: here in place or in a copy, and in `Run` as a plain value. -/
theorem same_change {func : Func} {a : Nat} (hf : m.checkFunc func = true)
    (hk : fits (m.known func) (pc + 1) (setState st a .owned) = true) (hw : Waits m func.results stack stack' fs)
    (hr : Fields cells rows w.rows) (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (ho : Frm.Owns ⟨st, regs, vals⟩ a p)
    (hc : cells[p]? = some c) (hi : ∀ v ∈ ys, Marked cells v) (he : x.parts = some (keys, xs)) (hx : ShowsAll cells ys xs) :
    Both (Together m) (State.change ⟨func, pc, regs, stack, depth, steps, cells, rows⟩ a p ys keys)
      (Drip.State.put ⟨func, pc, vals, stack', depth, steps, w, places, false⟩ a x) := by
  have hsize := (h.same _ (.head _)).1
  simp only [State.change, hc]
  split
  · next hn =>
    have hn : c.owner = .reg := by simpa using hn
    exact same_put hf hk hw (hr.other h.inside ⟨c, hc, hn⟩) hsize fun _ => h.change ho hc hn hi he hx
  · have e : c.items.foldl share cells = cells := by
      rw [← Array.foldl_toList]
      exact share_all fun v hv => h.inside p c hc v (Array.mem_toList_iff.mp hv)
    rw [e]
    exact same_put hf hk hw (hr.keep keeps_push) hsize fun hlt => h.fresh hi he hx hlt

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

theorem ShowsAll.append (h : ShowsAll cells vs xs) (h' : ShowsAll cells ws ys) : ShowsAll cells (vs ++ ws) (xs ++ ys) := by
  refine ⟨by simp [h.1, h'.1], fun j w y hw hy => ?_⟩
  rw [Array.getElem?_append] at hw hy
  rw [h.1] at hw
  split at hw
  · next e => simp only [e, ite_true] at hy; exact h.2 j w y hw hy
  · next e => simp only [e, ite_false] at hy; exact h'.2 _ w y hw hy

theorem ShowsAll.insert (h : ShowsAll cells vs xs) (hv : Shows cells v x) :
    ShowsAll cells (vs.insertIdxIfInBounds n v) (xs.insertIdxIfInBounds n x) := by
  unfold Array.insertIdxIfInBounds
  by_cases hn : n ≤ xs.size
  · have hn' : n ≤ vs.size := h.1 ▸ hn
    simp only [hn, hn', dite_true]
    refine ⟨by simpa using h.1, fun j w y hw hy => ?_⟩
    rw [Array.getElem?_insertIdx] at hw hy
    split at hw
    · next e => simp only [e, ite_true] at hy; exact h.2 j w y hw hy
    · next e =>
      simp only [e, ite_false] at hy
      split at hw
      · next e' =>
        simp only [e', ite_true] at hy
        split at hw <;> split at hy <;> cases hw <;> cases hy <;> first | exact hv | omega
      · next e' => simp only [e', ite_false] at hy; exact h.2 _ w y hw hy
  · have hn' : ¬ n ≤ vs.size := h.1 ▸ hn
    simpa only [hn, hn', dite_false] using h

theorem ShowsAll.erase (h : ShowsAll cells vs xs) : ShowsAll cells (vs.eraseIdxIfInBounds n) (xs.eraseIdxIfInBounds n) := by
  unfold Array.eraseIdxIfInBounds
  by_cases hn : n < xs.size
  · have hn' : n < vs.size := h.1 ▸ hn
    simp only [hn, hn', dite_true]
    refine ⟨by simp [h.1], fun j w y hw hy => ?_⟩
    rw [Array.getElem?_eraseIdx] at hw hy
    split at hw
    · next e => simp only [e, ite_true] at hy; exact h.2 j w y hw hy
    · next e => simp only [e, ite_false] at hy; exact h.2 _ w y hw hy
  · have hn' : ¬ n < vs.size := h.1 ▸ hn
    simpa only [hn, hn', dite_false] using h

theorem ShowsAll.keep (k : Keeps cells cells') (h : ShowsAll cells vs xs) : ShowsAll cells' vs xs :=
  ⟨h.1, fun j v x hv hx => (h.2 j v x hv hx).keep k⟩

/-! What `Run` finds by a key is at the same place here. -/

theorem find_key (xs : Array (Key × Value)) (k : Key) : (xs.map (·.1)).findIdx? (· = k) = findKey xs k := by
  simp [findKey, Array.findIdx?_map, Function.comp_def]

theorem find_there (h : findKey xs k = some n) : ∃ v, xs[n]? = some (k, v) ∧ xs.find? (·.1 = k) = some (k, v) := by
  obtain ⟨hlt, e, before⟩ := Array.findIdx?_eq_some_iff_getElem.mp h
  have e : xs[n].1 = k := by simpa using e
  refine ⟨xs[n].2, by rw [Array.getElem?_eq_getElem hlt, ← e], ?_⟩
  rw [Array.find?_eq_some_iff_getElem]
  exact ⟨by simp, n, hlt, by rw [← e], fun j hj => by simpa using before j hj⟩

theorem find_none (h : findKey xs k = none) : xs.find? (·.1 = k) = none := by
  rw [Array.find?_eq_none]
  exact fun x hx => by simpa using Array.findIdx?_eq_none_iff.mp h x hx

theorem map_erase {xs : Array α} (f : α → β) : (xs.eraseIdxIfInBounds n).map f = (xs.map f).eraseIdxIfInBounds n := by
  apply Array.ext_getElem?
  intro j
  unfold Array.eraseIdxIfInBounds
  by_cases h : n < xs.size
  · simp only [h, Array.size_map, dite_true, Array.getElem?_map, Array.getElem?_eraseIdx]
    split <;> rfl
  · simp [h]

theorem keys_set {xs : Array (Key × Value)} (h : xs[n]? = some (k, v)) :
    (xs.setIfInBounds n (k, v')).map (·.1) = xs.map (·.1) := by
  apply Array.ext_getElem?
  intro j
  simp only [Array.getElem?_map, Array.getElem?_setIfInBounds]
  split
  · next e => subst e; split <;> simp_all
  · rfl

/-! ## Fields of records -/

theorem Fields.push (h : Fields cells rows plain) (hx : ShowsAll cells vs row.fields) (hm : ∀ v ∈ vs, Marked cells v) :
    Fields cells (rows.push vs) (plain.push row) := by
  refine ⟨by simp [h.1], fun n ws r hw hr => ?_⟩
  rw [Array.getElem?_push] at hw hr
  rw [h.1] at hw
  split at hw
  · next e => simp only [e, ite_true] at hr; cases hw; cases hr; exact ⟨hx, fun _ v hv => .inl (hm v (Array.mem_of_getElem? hv))⟩
  · next e => simp only [e, ite_false] at hr; exact h.2 n ws r hw hr

theorem Fields.set (h : Fields cells rows plain) (hx : Shows cells v x) (hm : FieldVal cells n k v) :
    Fields cells (rows.modify n (·.setIfInBounds k v))
      (plain.modify n fun row => { row with fields := row.fields.setIfInBounds k x }) := by
  refine ⟨by simp [h.1], fun j ws r hw hr => ?_⟩
  rw [Array.getElem?_modify] at hw hr
  split at hw
  · next e =>
    simp only [e, ite_true] at hr
    obtain ⟨ws', hw', e1⟩ := Option.map_eq_some_iff.mp hw
    obtain ⟨r', hr', e2⟩ := Option.map_eq_some_iff.mp hr
    obtain ⟨h1, h2⟩ := h.2 j ws' r' hw' hr'
    subst e1 e2
    refine ⟨h1.set hx, fun col w hw => ?_⟩
    rw [Array.getElem?_setIfInBounds] at hw
    split at hw
    · next ec =>
      subst ec
      split at hw
      · cases hw; exact e ▸ hm
      · cases hw
    · exact h2 col w hw
  · next e => simp only [e, ite_false] at hr; exact h.2 j ws r hw hr

theorem Inv.empty (h : Inv cells fs) : Inv (cells.push ⟨.shared, keys, #[]⟩) fs :=
  h.keep keeps_push fun q c hc v hv => by
    rw [Array.getElem?_push] at hc
    split at hc
    · cases hc; simp at hv
    · exact (h.inside q c hc v hv).keep keeps_push

/-- A value that is read, in a memory with perhaps one more empty list or map: it shows the same, and has the mark. -/
def Given (o : State) (fs : List Frm) (r : State × Val) (x : Value) : Prop :=
  ∃ cells, r.1 = { o with cells } ∧ Keeps o.cells cells ∧ Inv cells fs ∧ Shows cells r.2 x ∧ Marked cells r.2

theorem same_zero (h : Inv o.cells fs) (t : UInt16) : Given o fs (o.zero (m.zero t)) (m.zero t) := by
  have same : ∀ {x : Value}, x.isPlain = true → Given o fs (o, .plain x) x := fun hx =>
    ⟨o.cells, rfl, fun q c hc => ⟨c, hc, rfl, .inl rfl⟩, h, .plain hx, fun _ e => by cases e⟩
  have new : ∀ {x : Value} {keys}, x.parts = some (keys, #[]) →
      Given o fs ({ o with cells := o.cells.push ⟨.shared, keys, #[]⟩ }, .ref o.cells.size) x := fun {x keys} hx =>
    ⟨_, rfl, keeps_push, h.empty, .ref (c := ⟨.shared, keys, #[]⟩) (by simp) hx rfl (by simp),
      fun p e => by cases e; exact ⟨⟨.shared, keys, #[]⟩, by simp, rfl⟩⟩
  unfold Module.zero
  cases m.ty t with
  | none => exact same rfl
  | some type => cases type <;> first | exact same rfl | exact new (by simp [Ty.zero, Value.parts])

theorem same_field (h : Inv o.cells fs) (hr : Fields o.cells o.rows s.world.rows) (hx : Shows o.cells v x) :
    Both (Given o fs) (o.field m types k v) (m.field s types k x) := by
  cases hx with
  | opt => exact .wrong
  | func => exact .wrong
  | ref _ hp => cases x <;> first | exact .wrong | cases hp
  | plain hx =>
    cases x with
    | record n =>
      cases n with
      | zero =>
        refine same_need.bind fun t _ e => ?_
        subst e
        exact same_zero h t
      | succ n =>
        cases hw : s.world.rows[n]? with
        | none => simp only [Module.field, hw]; exact .wrong
        | some row =>
          have hlt : n < o.rows.size := hr.1 ▸ (Array.getElem?_eq_some_iff.mp hw).1
          obtain ⟨h1, _⟩ := hr.2 n _ row (Array.getElem?_eq_getElem hlt) hw
          cases hf : row.fields[k]? with
          | none => simp only [Module.field, hw, Option.bind_some, hf]; exact .wrong
          | some y =>
            have hlt' : k < o.rows[n].size := h1.1 ▸ (Array.getElem?_eq_some_iff.mp hf).1
            have hsh := h1.2 k _ y (Array.getElem?_eq_getElem hlt') hf
            simp only [State.field, Module.field, hw, Array.getElem?_eq_getElem hlt, Option.bind_some, hf,
              Array.getElem?_eq_getElem hlt', Drip.need, lift, ok_bind]
            exact ⟨share o.cells o.rows[n][k], rfl, keeps_share, h.share, hsh.keep keeps_share, share_marks hsh⟩
    | _ => exact .wrong

theorem same_leave (ho : o.func = s.func) (hd : o.depth = s.depth) (hst : o.steps = s.steps) (hq : s.quiet = false)
    (h : Inv o.cells (⟨st, o.regs, s.regs⟩ :: fs)) (hw : Waits m s.func.results o.stack s.stack fs)
    (hf : Fields o.cells o.rows s.world.rows) (hr : ∀ j, j < s.func.results.size → stateOf st (b + j) = .owned)
    (hsize : (o.regs.extract b (b + s.func.results.size)).size = s.func.results.size)
    (hx : ShowsAll o.cells (o.regs.extract b (b + s.func.results.size)) (s.regs.extract b (b + s.func.results.size))) :
    Both (Together m) (o.leave (o.regs.extract b (b + s.func.results.size)))
      (s.leave (s.regs.extract b (b + s.func.results.size))) := by
  obtain ⟨func, pc, regs, stack, depth, steps, cells, rows⟩ := o
  obtain ⟨func', pc', vals, stack', depth', steps', w, places, quiet⟩ := s
  dsimp only at ho hd hst hq h hw hf hr hsize hx ⊢
  subst ho hd hst hq
  unfold State.leave Drip.State.leave
  match stack, stack', fs, hw with
  | [], [], [], _ => exact ⟨hx, hf⟩
  | ⟨wf, wpc, wregs⟩ :: ws, ⟨vf, vpc, vregs⟩ :: vs, ⟨fst, fregs, fvals⟩ :: fs, ⟨e1, e2, e3, e4, hc, ⟨st0, e5, hk⟩, hw⟩ =>
    dsimp only at e1 e2 e3 e4 e5 hc hk ⊢
    subst e1 e2 e3 e4 e5
    exact goOn hc hk (h.ret rfl hr hsize) hw hf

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
  refine h1.put setState_becomes hx hlt (fun p c e hc =>
    h.regOwn _ (.head _) b p c ⟨by rw [ho]; simp, e ▸ hv⟩ hc) fun p e hbare => ?_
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
      exact setState_lent e (e2.trans (h.alone _ (.head _) _ y p hbare e owns ⟨e2 ▸ hset, hr.2⟩))
  have below := (List.pairwise_cons.mp h.apart).1
  exact ⟨fun y hy ho' => absurd ho'.reads (nobody y hy), fun _ => nobody, fun g hg =>
    ⟨fun y ho' => absurd ho'.reads ((below g hg _ y p hbare).2 owns), fun _ y => (below g hg _ y p hbare).2 owns⟩⟩

/-- What `Lend a, b` does. -/
theorem Inv.lend (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (hset : stateOf st b ≠ .unset) (hv : regs[b]? = some v)
    (hx : Shows cells v x) (hlt : a < regs.size) :
    Inv cells (⟨setState st a (lendState st b), regs.setIfInBounds a v, vals.setIfInBounds a x⟩ :: fs) := by
  refine h.put setState_becomes hx hlt (fun p c e hc =>
    h.regOwn _ (.head _) b p c ⟨hset, e ▸ hv⟩ hc) fun p e hbare => ?_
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

/-- What `RemoveM` does when the key isn't there: the register gets the map that it has. -/
theorem Inv.again (h : Inv cells (⟨st, regs, vals⟩ :: fs)) (ho : stateOf st r = .owned) (hv : regs[r]? = some v)
    (hx : vals[r]? = some x) :
    Inv cells (⟨setState st r .owned, regs.setIfInBounds r v, vals.setIfInBounds r x⟩ :: fs) := by
  have same : ∀ {α : Type} {xs : Array α} {y : α}, xs[r]? = some y → xs.setIfInBounds r y = xs := fun {α xs y} hy => by
    apply Array.ext_getElem?
    intro j
    rw [Array.getElem?_setIfInBounds]
    split
    · next e => subst e; rw [hy, ite_eq_left (Array.getElem?_eq_some_iff.mp hy).1]
    · rfl
  rw [same hv, same hx]
  refine h.forget (fun j hj => ⟨?_, rfl⟩) rfl
  by_cases e : r = j
  · subst e; exact (setState_becomes.this hj).trans ho.symm
  · exact setState_becomes.others j e hj

/-! Most instructions only read what is plain and set a register to something plain. For them `numbers` goes along the
instruction, with what the check says in `hl`. -/

attribute [local irreducible] State.int State.num State.bool State.text State.record State.pair Drip.State.int
  Drip.State.num Drip.State.bool Drip.State.text Drip.State.record Drip.State.pair

set_option hygiene false in
local macro "known" : term => `(by with_reducible first
  | exact hl | exact hl.2 | exact hl.1 | exact hl.1.1 | exact hl.1.2 | exact hl.1.1.1 | exact hl.1.1.2 | exact hl.2.1 | exact hl.2.2)

set_option hygiene false in
local macro "numbers" : tactic => `(tactic| repeat' first
  | (refine (same_int hs known).bind fun _ _ e => ?_; subst e)
  | (refine (same_num hs known).bind fun _ _ e => ?_; subst e)
  | (refine (same_text hs known).bind fun _ _ e => ?_; subst e)
  | (refine (same_bool hs known).bind fun _ _ e => ?_; subst e)
  | (refine (same_record hs known).bind fun _ _ e => ?_; subst e)
  | (refine (same_pair hs known known).bind fun _ _ e => ?_; subst e)
  | (refine same_need.bind fun _ _ e => ?_; subst e)
  | (refine same_whole.bind fun _ _ e => ?_; subst e)
  | (refine same_floor.bind fun _ _ e => ?_; subst e)
  | refine same_steps rfl fun _ => ?_
  | exact same_set hf known hw hr h rfl
  | exact goOn hf known h hw hr
  | exact Both.bug
  | split)

/-- A function value holds as many values as its case takes along. -/
theorem taken_size (g : Good m last s) (hi : s.func.code[s.pc]? = some i) (hop : i.op = .CallF)
    (hof : m.values[i.at]? = some of) (hx : s.regs[i.row + of.beforeInputs]? = some (.func k xs))
    (hcase : of.cases[k]? = some case) (ht : m.along case = some types) : types.size = xs.size := by
  obtain ⟨st, hknown, g⟩ := g
  obtain ⟨i', hi', hc, _, hw⟩ := func_ins g.func hknown
  rw [hi] at hi'; cases hi'
  simp only [Module.checkIns, hop, hof, Bool.and_eq_true] at hc
  simp only [Module.waysOn, hop, hof, leads_if, leads_one, Bool.and_eq_true] at hw
  obtain ⟨_, ⟨_, hfunc⟩, _⟩ := hc
  split at hfunc
  · next at_ hreg =>
    have hat : at_.toNat = i.at := by simpa using hfunc
    obtain ⟨v, hv, hty⟩ := g.regs.get hw.1.1 hreg
    have e : v = .func k xs := by
      cases hr : s.regs[i.row + of.beforeInputs]? with
      | none => rw [hr] at hx; cases hx
      | some y => simp_all
    subst e
    cases hty with
    | func hc' hsize _ =>
      obtain ⟨_, x, e, hx', hc'', ht'⟩ := case_some hc'
      cases e
      rw [hat, hof] at hx'; cases hx'
      rw [hcase] at hc''; cases hc''
      rw [ht] at ht'; cases ht'
      exact hsize
  · cases hfunc

set_option maxHeartbeats 1000000 in
/-- One step keeps both together, or both end in the same way. -/
theorem step_same (hm : m.check = true) (g : Good m last s) (h : Together m o s) : Both (Together m) (step m o) (m.step s) := by
  obtain ⟨func, pc, regs, stack, depth, steps, cells, rows⟩ := o
  have hregs : s.func.regs.size = s.regs.size := by obtain ⟨_, _, g⟩ := g; exact g.regs.1
  have taken := fun i of k xs case types => taken_size (i := i) (of := of) (k := k) (xs := xs) (case := case) (types := types) g
  clear g
  obtain ⟨func', pc', vals, stack', depth', steps', w, places, quiet⟩ := s
  obtain ⟨e1, e2, e3, e4, e5, hf, st, fs, hknown, h, hw, hr⟩ := h
  dsimp only at e1 e2 e3 e4 e5 hf hknown h hw hr hregs taken
  subst e1 e2 e3 e4 e5
  obtain ⟨i, hi, hc, _, hl⟩ := func_ins hf hknown
  have hs := h.same _ (.head _)
  have hsize : regs.size = vals.size := hs.1
  unfold step Module.step
  simp only [hi]
  unfold Module.waysOn at hl
  cases hop : i.op <;> simp only [hop] at hl ⊢ <;>
    try simp only [Bool.and_eq_true, bne_iff_ne, leads_if, leads_nil, leads_one, leads_two] at hl
  case Int | IntK | Num | Bool | Text | Nil | AddI | SubI | MulI | DivI | RemI | AddIK | MulIK | RemIK | AddN | SubN | MulN
      | DivN | RemN | ToNum | Floor | ScaleN | MulAddN | EqI | LtI | LeI | EqN | LtN | LeN | EqT | LtT | EqR | Not | Jump
      | Back | JumpIf | JumpNot | JumpLtI | JumpLeI | JumpLtIK | Join | LenT | IntT | NumT | FindT | ReadN => numbers
  case Move | MoveW =>
    refine (same_get hs hl.1).bind fun v x ⟨_, _, hx⟩ => ?_
    exact same_put hf hl.2 hw (hr.keep keeps_share) hsize fun hlt =>
      h.share.putMarked (hx.keep keeps_share) hlt (share_marks hx)
  case Take | TakeW =>
    obtain ⟨⟨_, ho⟩, hk⟩ := hl
    refine (same_get hs (owned_set ho)).bind fun v x ⟨hv, _, hx⟩ => ?_
    exact same_put hf hk hw hr (by simpa using hsize) (h.take (isOwned_iff.mp ho) hv hx)
  case Lend | LendW =>
    obtain ⟨⟨hset, _⟩, hk⟩ := hl
    refine (same_get hs hset).bind fun v x ⟨hv, _, hx⟩ => ?_
    exact same_put hf hk hw hr hsize (h.lend (isSet_iff.mp hset) hv hx)
  case Loop =>
    refine same_steps rfl fun n => (same_int hs hl.1.1).bind fun _ _ e => ?_
    subst e
    refine same_whole.bind fun k _ e => ?_
    subst e
    refine (put_both hsize (h.putPlain (x := .int k) rfl)).bind fun _ _ ⟨e1, e2, h'⟩ => ?_
    subst e1 e2
    refine (same_int (h'.same _ (.head _)) hl.1.2).bind fun _ _ e => ?_
    subst e
    split
    · exact goOn hf hl.2.2 h' hw hr
    · exact goOn hf hl.2.1 h' hw hr
  case Some =>
    refine (same_get hs hl.1).bind fun v x ⟨_, _, hx⟩ => ?_
    exact same_put hf hl.2 hw (hr.keep keeps_share) hsize fun hlt =>
      h.share.putMarked (.opt (share_marks hx) (hx.keep keeps_share)) hlt (share_marks (v := v) hx)
  case JumpNil =>
    refine (same_get hs hl.1).bind fun v x ⟨_, _, hx⟩ => ?_
    cases hx with
    | plain hx => cases x <;> first | exact goOn hf hl.2.2 h hw hr | exact .wrong | cases hx
    | opt hm hx => exact same_put hf hl.2.1 hw hr hsize fun hlt => h.putMarked hx hlt hm
    | func => exact .wrong
    | ref _ hp => cases x <;> first | exact .wrong | cases hp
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
        have ha : (vals.extract 0 i.row).size = i.row := by
          simp only [Module.checkIns, hop, hg, Bool.and_eq_true] at hc
          obtain ⟨_, ha⟩ := Option.isSome_iff_exists.mp hc.2.1.1.1
          have := reg_lt ha
          rw [Array.size_extract]; omega
        have before : i.row < i.row + g.beforeInputs := by
          have : 0 < g.beforeInputs := by unfold Func.beforeInputs; omega
          omega
        have h' := h.call (g := g) (along := #[]) (xs := #[]) before (by simp) (by simpa using hgive) hc' (by simp) ⟨rfl, by simp⟩
        simp only [Array.empty_append] at h'
        exact goOn hgood (func_entry hgood) h' ⟨rfl, rfl, rfl, rfl, hf, ⟨st, by rw [ha], by rw [ha]; exact hl.2⟩, hw⟩ hr
  case NewF =>
    cases hcase : m.caseOf (m.reg func i.a.toNat) i.at with
    | none => exact .wrong
    | some it =>
      obtain ⟨case, types⟩ := it
      simp only [hcase, leads_if, leads_one] at hl
      refine (same_span hs fun j hj => all_true hl.1 j hj).bind fun vs xs ⟨_, _, _, hx⟩ => ?_
      have hm := shares_mark (cells := cells) (vs := vs.toList) fun v hv => by
        obtain ⟨j, hj, e⟩ := Array.mem_iff_getElem.mp (Array.mem_toList_iff.mp hv)
        exact ⟨_, hx.2 j v _ (by rw [Array.getElem?_eq_getElem hj, e]) (Array.getElem?_eq_getElem (hx.1 ▸ hj))⟩
      rw [← Array.foldl_toList]
      generalize hc' : vs.toList.foldl share cells = cells' at hm
      have k : Keeps cells (cells'.push ⟨.shared, none, vs⟩) := hc' ▸ keeps_shares.trans keeps_push
      have hsz : cells.size = cells'.size := hc' ▸ size_shares.symm
      rw [hsz]
      refine same_put hf hl.2 hw (hr.keep k) hsize fun hlt => Inv.putMarked ?_ (.func (c := ⟨.shared, none, vs⟩) (by simp) rfl hx.1
        fun j v x hv hy => (hx.2 j v x hv hy).keep k) hlt fun p e => ?_
      · refine (hc' ▸ h.shares (vs := vs.toList)).keep keeps_push fun q c hc v hv => ?_
        rw [Array.getElem?_push] at hc
        split at hc
        · cases hc; exact (hm v (Array.mem_toList_iff.mpr hv)).keep keeps_push
        · exact ((hc' ▸ h.shares (vs := vs.toList)).inside q c hc v hv).keep keeps_push
      · cases e; exact ⟨⟨.shared, none, vs⟩, by simp, rfl⟩
  case CallF =>
    cases hof : m.values[i.at]? with
    | none => exact .wrong
    | some of =>
      simp only [hof, leads_if, leads_one] at hl
      obtain ⟨⟨hset, hgive⟩, hk⟩ := hl
      obtain ⟨v, x, hv, hx, hsh⟩ := hs.2 _ (isSet_iff.mp hset)
      dsimp only at hv hx
      simp only [Drip.need, lift, ok_bind, hv, hx]
      cases hsh with
      | opt => exact .wrong
      | ref _ hp => cases x <;> first | exact .wrong | cases hp
      | plain hp => cases x <;> first | exact .bug | exact .wrong | cases hp
      | @func p c xs k hc' hmark hsz hall =>
        cases hcase : of.cases[k]? with
        | none => simp only [hcase, Option.bind_none]; exact .wrong
        | some case =>
          obtain ⟨g, types, hg, ht, hn, _, hres, hlent⟩ := case_good hm hof hcase
          have hcount : types.size = c.items.size := (taken _ _ _ _ _ _ hi hop hof hx hcase ht).trans hsz.symm
          simp only [hcase, Option.bind_some, hg, hc', Bool.false_and, Bool.false_eq_true, ite_false, ok_bind]
          refine same_steps rfl fun n => ?_
          dsimp only
          split
          · exact rfl
          · refine (same_span hs fun j hj => ?_).bind fun vs ys ⟨e1, e2, hsz', _⟩ => ?_
            · rw [isSet_iff]
              intro e
              have := all_true hgive j hj
              rw [e] at this
              cases this
            subst e1 e2
            have hgood := func_good hm hg
            simp only [Module.checkIns, hop, hof, Bool.and_eq_true] at hc
            have ha : (vals.extract 0 i.row).size = i.row := by
              obtain ⟨_, ⟨_, ha⟩, _⟩ := hc
              split at ha
              · next hreg => have := reg_lt hreg; rw [Array.size_extract]; omega
              · cases ha
            have before : i.row < i.row + of.beforeInputs + 1 := by omega
            have hgive : ∀ j, j < of.inputs.size → mayGive i.row (g.lent.getD (c.items.size + j) false)
                (stateOf st (i.row + of.beforeInputs + 1 + j)) = true := fun j hj => by
              have h1 := all_true hgive j hj
              cases hle : of.lent.getD j false with
              | true => rw [← hcount, hlent j hj hle]; rwa [hle] at h1
              | false => rw [hle] at h1; rw [give_owned h1]; rfl
            have h' := h.call (g := g) before (by rw [hn, hcount]) hgive hsz' (h.inside p c hc') ⟨hsz, hall⟩
            exact goOn hgood (func_entry hgood) h' ⟨rfl, rfl, rfl, rfl, hf, ⟨st, by rw [ha], by rw [ha, (same_row hres).1]; exact hk⟩, hw⟩ hr
  case Ret =>
    have ho : ∀ j, j < func.results.size → stateOf st (i.a.toNat + j) = .owned := fun j hj =>
      isOwned_iff.mp (all_true hl.1 j hj)
    refine (same_span hs fun j hj => by rw [isSet_iff, ho j hj]; simp).bind fun vs xs ⟨e1, e2, hc, hx⟩ => ?_
    subst e1 e2
    exact same_leave (o := ⟨func, pc, regs, stack, depth, steps, cells, rows⟩)
      (s := ⟨func, pc, vals, stack', depth, steps, w, places, false⟩) rfl rfl rfl rfl h hw hr ho hc hx
  case Stop => exact rfl
  case New =>
    cases hrec : m.recordOf (m.reg func i.a.toNat) with
    | none => exact .wrong
    | some it =>
      obtain ⟨r, types⟩ := it
      simp only [hrec, leads_if, leads_one] at hl
      refine (same_span hs fun j hj => all_true hl.1 j hj).bind fun vs xs ⟨_, _, _, hx⟩ => ?_
      have hm := shares_mark (cells := cells) (vs := vs.toList) fun v hv => by
        obtain ⟨j, hj, e⟩ := Array.mem_iff_getElem.mp (Array.mem_toList_iff.mp hv)
        exact ⟨_, hx.2 j v _ (by rw [Array.getElem?_eq_getElem hj, e]) (Array.getElem?_eq_getElem (hx.1 ▸ hj))⟩
      dsimp only
      rw [← Array.foldl_toList]
      simp only [Array.size_push, hr.1]
      exact same_set hf hl.2 hw ((hr.keep keeps_shares).push (hx.keep keeps_shares) fun v hv =>
        hm v (Array.mem_toList_iff.mpr hv)) h.shares rfl
  case NoRow =>
    cases m.reg func i.a.toNat with
    | none => exact same_set hf hl hw hr h rfl
    | some type => cases type <;> exact same_set hf hl hw hr h rfl
  case GetF =>
    refine same_need.bind fun ⟨_, types⟩ _ e => (same_get hs hl.1).bind fun v x ⟨_, _, hx⟩ => ?_
    subst e
    refine (same_field h hr hx).bind fun ⟨_, v'⟩ y ⟨cells', e, k, h', hy, hm⟩ => ?_
    dsimp only at e hy hm
    subst e
    exact same_put hf hl.2 hw (hr.keep k) hsize fun hlt => h'.putMarked hy hlt hm
  case SetF =>
    refine (same_get hs hl.1.2).bind fun v x ⟨_, _, hx⟩ => (same_record hs hl.1.1).bind fun n _ e => ?_
    subst e
    cases n with
    | zero => exact .bug
    | succ n =>
      dsimp only
      cases hy : w.rows[n]?.bind (·.fields[i.at]?) with
      | none => exact .wrong
      | some old =>
        obtain ⟨row, h1, h2⟩ := Option.bind_eq_some_iff.mp hy
        have hlt : n < rows.size := hr.1 ▸ (Array.getElem?_eq_some_iff.mp h1).1
        have hlt' : i.at < rows[n].size :=
          (hr.2 n _ row (Array.getElem?_eq_getElem hlt) h1).1.1 ▸ (Array.getElem?_eq_some_iff.mp h2).1
        simp only [Array.getElem?_eq_getElem hlt, Option.bind_some, Array.getElem?_eq_getElem hlt']
        have k := (keeps_share (cells := cells) (v := rows[n][i.at])).trans (keeps_share (v := v))
        exact goOn hf hl.2 h.share.share hw ((hr.keep k).set (hx.keep k) (.inl (share_marks (hx.keep keeps_share))))
  case AddF =>
    refine (same_get hs hl.1.2).bind fun v x ⟨_, _, hx⟩ => (same_record hs hl.1.1).bind fun n _ e => ?_
    subst e
    cases n with
    | zero => exact .bug
    | succ n =>
      dsimp only
      cases hy : w.rows[n]?.bind (·.fields[i.at]?) with
      | none => exact .wrong
      | some old =>
        obtain ⟨row, h1, h2⟩ := Option.bind_eq_some_iff.mp hy
        have hlt : n < rows.size := hr.1 ▸ (Array.getElem?_eq_some_iff.mp h1).1
        have both := (hr.2 n _ row (Array.getElem?_eq_getElem hlt) h1).1
        have hlt' : i.at < rows[n].size := both.1 ▸ (Array.getElem?_eq_some_iff.mp h2).1
        simp only [Array.getElem?_eq_getElem hlt, Option.bind_some, Array.getElem?_eq_getElem hlt']
        exact (same_sum (both.2 _ _ _ (Array.getElem?_eq_getElem hlt') h2) hx).bind fun _ _ hnew =>
          goOn hf hl.2 h hw (hr.set hnew.1 (.inl hnew.2))
  case NewL => exact same_put hf hl hw (hr.keep keeps_push) hsize fun hlt => h.fresh (by simp) rfl ⟨rfl, by simp⟩ hlt
  case LenL =>
    refine (same_list hs hl.1).bind fun ⟨p, c⟩ xs ⟨_, _, _, hx⟩ => ?_
    dsimp only at hx ⊢
    rw [show c.items.size = xs.size from hx.1]
    numbers
  case GetL =>
    refine (same_list hs hl.1.1).bind fun ⟨p, c⟩ xs ⟨_, hc, _, hx⟩ => (same_int hs hl.1.2).bind fun n _ e => ?_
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
      exact same_put hf hl.2 hw hr hsize fun hr => h.putMarked (hx.get hlt) hr hm
  case TryL =>
    refine (same_list hs hl.1.1).bind fun ⟨p, c⟩ xs ⟨_, hc, _, hx⟩ => (same_int hs hl.1.2).bind fun n _ e => ?_
    subst e
    dsimp only at hc hx ⊢
    rw [show c.items.size = xs.size from hx.1]
    cases hn : inside n xs.size with
    | none => exact goOn hf hl.2.2 h hw hr
    | some k =>
      have hlt := inside_lt hn
      exact same_put hf hl.2.1 hw hr hsize fun hr =>
        h.putMarked (hx.get hlt) hr (h.inside p c hc _ (getD_mem (hx.1 ▸ hlt)))
  case GetLF =>
    refine same_need.bind fun ⟨_, types⟩ _ e => (same_list hs hl.1.1).bind fun ⟨p, c⟩ xs ⟨_, hc, _, hx⟩ =>
      (same_int hs hl.1.2).bind fun n _ e' => ?_
    subst e e'
    dsimp only at hc hx ⊢
    rw [show c.items.size = xs.size from hx.1]
    cases hn : inside n xs.size with
    | none => exact rfl
    | some k =>
      refine (same_field h hr (hx.get (inside_lt hn))).bind fun ⟨_, v'⟩ y ⟨cells', e, k, h', hy, hm⟩ => ?_
      dsimp only at e hy hm
      subst e
      exact same_put hf hl.2 hw (hr.keep k) hsize fun hlt => h'.putMarked hy hlt hm
  case Each =>
    refine same_steps rfl fun _ => (same_list hs hl.1.1).bind fun ⟨p, c⟩ xs ⟨_, hc, _, hx⟩ =>
      (same_int hs hl.1.2).bind fun _ _ e => ?_
    subst e
    refine same_whole.bind fun n _ e => ?_
    subst e
    refine (put_both hsize (h.putPlain (x := .int n) rfl)).bind fun _ _ ⟨e1, e2, h'⟩ => ?_
    subst e1 e2
    dsimp only at hc hx ⊢
    rw [show c.items.size = xs.size from hx.1]
    cases hn : inside n xs.size with
    | none => exact goOn hf hl.2.1 h' hw hr
    | some k =>
      have hlt := inside_lt hn
      refine (put_both (by simpa using hsize) fun hr =>
        h'.putMarked (new := .owned) (hx.get (d := .junk) (d' := .nil) hlt) hr (h.inside p c hc _ (getD_mem (hx.1 ▸ hlt)))).bind
        fun _ _ ⟨e1, e2, h''⟩ => ?_
      subst e1 e2
      exact goOn hf hl.2.2 h'' hw hr
  case SumF =>
    refine same_need.bind fun ⟨_, types⟩ _ e => (same_list hs hl.1).bind fun ⟨p, c⟩ xs ⟨_, hc, _, hx⟩ => ?_
    subst e
    dsimp only at hc hx ⊢
    rw [show c.items.size = xs.size from hx.1]
    refine same_steps rfl fun _ => ?_
    have hlen : c.items.toList.length = xs.toList.length := by simpa using hx.1
    have hall : ∀ (j : Nat) v x, c.items.toList[j]? = some v → xs.toList[j]? = some x → Shows cells v x :=
      fun j v x hv hy => hx.2 j v x (by simpa using hv) (by simpa using hy)
    dsimp only
    cases m.reg func i.a.toNat with
    | none => exact .wrong
    | some type => cases type with
      | int =>
        refine (same_foldl (fun a v x hv => ?_) hlen hall).bind fun _ _ e => ?_
        · refine (same_field h hr hv).bind fun ⟨_, v'⟩ y ⟨_, _, _, _, hy, _⟩ => ?_
          dsimp only at hy
          cases hy with
          | plain => cases y <;> first | exact same_whole | exact .wrong
          | opt => exact .wrong
          | func => exact .wrong
          | ref _ hp => cases y <;> first | exact .wrong | cases hp
        · subst e; exact same_set hf hl.2 hw hr h rfl
      | num =>
        refine (same_foldl (fun a v x hv => ?_) hlen hall).bind fun _ _ e => ?_
        · refine (same_field h hr hv).bind fun ⟨_, v'⟩ y ⟨_, _, _, _, hy, _⟩ => ?_
          dsimp only at hy
          cases hy with
          | plain => cases y <;> first | exact rfl | exact .wrong
          | opt => exact .wrong
          | func => exact .wrong
          | ref _ hp => cases y <;> first | exact .wrong | cases hp
        · subst e; exact same_set hf hl.2 hw hr h rfl
      | _ => exact .wrong
  case SortL =>
    refine (same_list hs hl.1).bind fun ⟨p, c⟩ xs ⟨_, _, _, hx⟩ => ?_
    dsimp only at hx ⊢
    rw [same_keys hx]
    refine same_steps rfl fun _ => same_put hf hl.2 hw (hr.keep keeps_push) hsize fun hlt =>
      h.fresh (fun v hv => ?_) rfl ⟨by simp, fun j v x hv hx => ?_⟩ hlt
    · obtain ⟨_, _, rfl⟩ := Array.mem_map.mp hv
      exact fun _ e => by cases e
    · simp only [Array.getElem?_map, Option.map_eq_some_iff] at hv hx
      obtain ⟨t, h1, rfl⟩ := hv
      obtain ⟨t', h2, rfl⟩ := hx
      cases h1.symm.trans h2
      exact .plain rfl
  case SetL =>
    refine (same_int hs hl.1.1.1).bind fun n _ e => (same_get hs hl.1.1.2).bind fun v x ⟨_, _, hv⟩ =>
      (same_list hs (owned_set hl.1.2)).bind fun ⟨p, c⟩ xs ⟨hp, hc, _, hx⟩ => ?_
    subst e
    dsimp only at hc hx hp ⊢
    rw [show c.items.size = xs.size from hx.1]
    cases hn : inside n xs.size with
    | none => exact rfl
    | some k =>
      dsimp only
      rw [clear_put]
      obtain ⟨c', hc', _⟩ := keeps_share (v := v) p c hc
      refine same_change hf hl.2 hw (hr.keep keeps_share) h.share ⟨isOwned_iff.mp hl.1.2, hp⟩ hc' (fun w hw' => ?_) rfl
        ((hx.keep keeps_share).set (hv.keep keeps_share))
      rcases mem_set hw' with hw' | hw'
      · exact (h.inside p c hc w hw').keep keeps_share
      · subst hw'; exact share_marks hv
  case Push =>
    refine (same_get hs hl.1.1).bind fun v x ⟨_, _, hv⟩ =>
      (same_list hs (owned_set hl.1.2)).bind fun ⟨p, c⟩ xs ⟨hp, hc, _, hx⟩ => ?_
    dsimp only at hc hx hp ⊢
    rw [clear_put]
    obtain ⟨c', hc', _⟩ := keeps_share (v := v) p c hc
    refine same_change hf hl.2 hw (hr.keep keeps_share) h.share ⟨isOwned_iff.mp hl.1.2, hp⟩ hc' (fun w hw' => ?_) rfl
      ((hx.keep keeps_share).push (hv.keep keeps_share))
    rcases Array.mem_push.mp hw' with hw' | hw'
    · exact (h.inside p c hc w hw').keep keeps_share
    · subst hw'; exact share_marks hv
  case Insert =>
    refine (same_int hs hl.1.1.1).bind fun n _ e => (same_get hs hl.1.1.2).bind fun v x ⟨_, _, hv⟩ =>
      (same_list hs (owned_set hl.1.2)).bind fun ⟨p, c⟩ xs ⟨hp, hc, _, hx⟩ => ?_
    subst e
    dsimp only at hc hx hp ⊢
    rw [show c.items.size = xs.size from hx.1]
    refine same_steps rfl fun _ => ?_
    cases hn : inside n (xs.size + 1) with
    | none => exact rfl
    | some k =>
      dsimp only
      rw [clear_put]
      obtain ⟨c', hc', _⟩ := keeps_share (v := v) p c hc
      refine same_change hf hl.2 hw (hr.keep keeps_share) h.share ⟨isOwned_iff.mp hl.1.2, hp⟩ hc' (fun w hw' => ?_) rfl
        ((hx.keep keeps_share).insert (hv.keep keeps_share))
      rcases mem_insert hw' with hw' | hw'
      · exact (h.inside p c hc w hw').keep keeps_share
      · subst hw'; exact share_marks hv
  case Append =>
    refine (same_list hs hl.1.1.1.1).bind fun ⟨q, d⟩ ys ⟨_, hd, _, hy⟩ =>
      (same_list hs (owned_set hl.1.2)).bind fun ⟨p, c⟩ xs ⟨hp, hc, _, hx⟩ => ?_
    dsimp only at hc hd hx hy hp ⊢
    rw [show d.items.size = ys.size from hy.1]
    refine same_steps rfl fun _ => ?_
    dsimp only
    rw [clear_put]
    refine same_change hf hl.2 hw hr h ⟨isOwned_iff.mp hl.1.2, hp⟩ hc (fun w hw' => ?_) rfl (hx.append hy)
    rcases Array.mem_append.mp hw' with hw' | hw'
    · exact h.inside p c hc w hw'
    · exact h.inside q d hd w hw'
  case RemoveL =>
    refine (same_int hs hl.1.1).bind fun n _ e =>
      (same_list hs (owned_set hl.1.2)).bind fun ⟨p, c⟩ xs ⟨hp, hc, _, hx⟩ => ?_
    subst e
    dsimp only at hc hx hp ⊢
    rw [show c.items.size = xs.size from hx.1]
    refine same_steps rfl fun _ => ?_
    cases hn : inside n xs.size with
    | none => exact rfl
    | some k =>
      dsimp only
      rw [clear_put]
      exact same_change hf hl.2 hw hr h ⟨isOwned_iff.mp hl.1.2, hp⟩ hc (fun w hw' => h.inside p c hc w (mem_erase hw')) rfl
        hx.erase
  case NewM =>
    exact same_put hf hl hw (hr.keep keeps_push) hsize fun hlt =>
      h.fresh (xs := #[]) (by simp) (by simp [Value.parts]) ⟨rfl, by simp⟩ hlt
  case LenM =>
    refine (same_map hs hl.1).bind fun ⟨p, c, keys⟩ xs ⟨_, _, _, _, hx⟩ => ?_
    dsimp only at hx ⊢
    rw [show c.items.size = xs.size by simpa using hx.1]
    numbers
  case TryM =>
    refine (same_key hs hl.1.2).bind fun k _ e => (same_map hs hl.1.1).bind fun ⟨p, c, keys⟩ xs ⟨_, _, hc, e', hx⟩ => ?_
    subst e
    dsimp only at hc hx e' ⊢
    subst e'
    rw [find_key]
    cases hn : findKey xs k with
    | none => simp only [find_none hn]; exact goOn hf hl.2.2 h hw hr
    | some n =>
      obtain ⟨v, h1, h2⟩ := find_there hn
      have hlt : n < c.items.size := by have := hx.1; have := (Array.getElem?_eq_some_iff.mp h1).1; simp_all
      simp only [h2]
      refine same_put hf hl.2.1 hw hr hsize fun hr => h.putMarked ?_ hr (h.inside p c hc _ (getD_mem hlt))
      exact hx.2 n _ v (by simp [Array.getD, hlt]) (by simp [h1])
  case SetM =>
    refine (same_key hs hl.1.1.1).bind fun k _ e => (same_get hs hl.1.1.2).bind fun v x ⟨_, _, hv⟩ =>
      (same_map hs (owned_set hl.1.2)).bind fun ⟨p, c, keys⟩ xs ⟨hp, _, hc, e', hx⟩ => ?_
    subst e
    dsimp only at hc hx hp e' ⊢
    subst e'
    rw [find_key]
    obtain ⟨c', hc', _⟩ := keeps_share (v := v) p c hc
    cases hn : findKey xs k with
    | none =>
      dsimp only
      rw [clear_put]
      refine same_change hf hl.2 hw (hr.keep keeps_share) h.share ⟨isOwned_iff.mp hl.1.2, hp⟩ hc' (fun w hw' => ?_)
        (by simp [Value.parts]) ((hx.keep keeps_share).push (hv.keep keeps_share))
      rcases Array.mem_push.mp hw' with hw' | hw'
      · exact (h.inside p c hc w hw').keep keeps_share
      · subst hw'; exact share_marks hv
    | some n =>
      obtain ⟨_, h1, _⟩ := find_there hn
      dsimp only
      rw [clear_put]
      refine same_change hf hl.2 hw (hr.keep keeps_share) h.share ⟨isOwned_iff.mp hl.1.2, hp⟩ hc' (fun w hw' => ?_)
        (by simp only [Value.parts, keys_set h1, Array.map_setIfInBounds]) ((hx.keep keeps_share).set (hv.keep keeps_share))
      rcases mem_set hw' with hw' | hw'
      · exact (h.inside p c hc w hw').keep keeps_share
      · subst hw'; exact share_marks hv
  case RemoveM =>
    refine (same_key hs hl.1.1).bind fun k _ e =>
      (same_map hs (owned_set hl.1.2)).bind fun ⟨p, c, keys⟩ xs ⟨hp, hm, hc, e', hx⟩ => ?_
    subst e
    dsimp only at hc hx hp hm e' ⊢
    subst e'
    rw [find_key, show c.items.size = xs.size by simpa using hx.1]
    refine same_steps rfl fun _ => ?_
    cases hn : findKey xs k with
    | none =>
      dsimp only
      rw [clear_put]
      exact same_put hf hl.2 hw hr hsize fun _ => h.again (isOwned_iff.mp hl.1.2) hp hm
    | some n =>
      dsimp only
      rw [clear_put]
      exact same_change hf hl.2 hw hr h ⟨isOwned_iff.mp hl.1.2, hp⟩ hc (fun w hw' => h.inside p c hc w (mem_erase hw'))
        (by simp only [Value.parts, map_erase]) hx.erase
  case KeyM =>
    refine (same_map hs hl.1.1).bind fun ⟨p, c, keys⟩ xs ⟨_, _, _, e, hx⟩ => (same_int hs hl.1.2).bind fun n _ e' => ?_
    subst e'
    dsimp only at hx e ⊢
    subst e
    rw [show c.items.size = xs.size by simpa using hx.1]
    cases hn : inside n xs.size with
    | none => exact rfl
    | some k =>
      have hlt := inside_lt hn
      simp only [Array.getElem?_map, Array.getElem?_eq_getElem hlt, Option.map_some, Drip.need]
      exact same_set hf hl.2 hw hr h (by cases xs[k].1 <;> rfl)
  case JoinL =>
    refine (same_list hs hl.1.1).bind fun ⟨p, c⟩ xs ⟨_, _, _, hx⟩ => (same_text hs hl.1.2).bind fun _ _ e => ?_
    subst e
    dsimp only at hx ⊢
    rw [show c.items.size = xs.size from hx.1]
    refine same_steps rfl fun _ => (same_texts (cells := cells) (by simpa using hx.1) fun j v x hv hy =>
      hx.2 j v x (by simpa using hv) (by simpa using hy)).bind fun _ _ e => ?_
    subst e
    exact same_set hf hl.2 hw hr h rfl
  case CutT =>
    refine (same_text hs hl.1.1.1).bind fun _ _ e1 => (same_int hs hl.1.1.2).bind fun _ _ e2 =>
      (same_int hs hl.1.2).bind fun _ _ e3 => ?_
    subst e1 e2 e3
    refine same_steps rfl fun _ => ?_
    split
    · exact same_set hf hl.2 hw hr h rfl
    · exact .bug
  case SplitT =>
    refine (same_text hs hl.1.1).bind fun _ _ e1 => (same_text hs hl.1.2).bind fun _ _ e2 => ?_
    subst e1 e2
    refine same_steps rfl fun _ => same_put hf hl.2 hw (hr.keep keeps_push) hsize fun hlt =>
      h.fresh (fun v hv => ?_) rfl ⟨by simp, fun j v x hv hx => ?_⟩ hlt
    · obtain ⟨_, _, rfl⟩ := Array.mem_map.mp hv
      exact fun _ e => by cases e
    · simp only [Array.getElem?_map, Option.map_eq_some_iff] at hv hx
      obtain ⟨t, h1, rfl⟩ := hv
      obtain ⟨t', h2, rfl⟩ := hx
      cases h1.symm.trans h2
      exact .plain rfl
  case CharT =>
    refine (same_int hs hl.1).bind fun n _ e => ?_
    subst e
    cases charText n with
    | none => exact .bug
    | some => exact same_set hf hl.2 hw hr h rfl
  case CodesT =>
    refine (same_text hs hl.1).bind fun _ _ e => ?_
    subst e
    refine same_steps rfl fun _ => same_put hf hl.2 hw (hr.keep keeps_push) hsize fun hlt =>
      h.fresh (fun v hv => ?_) rfl ⟨by simp, fun j v x hv hx => ?_⟩ hlt
    · obtain ⟨_, _, rfl⟩ := Array.mem_map.mp hv
      exact fun _ e => by cases e
    · simp only [Array.getElem?_map, Option.map_eq_some_iff] at hv hx
      obtain ⟨t, h1, rfl⟩ := hv
      obtain ⟨t', h2, rfl⟩ := hx
      cases h1.symm.trans h2
      exact .plain rfl
  all_goals exact Both.leftOut

/-! ## A whole run -/

theorem load_rows (w : World) (m : Module) : (w.load m).1.rows = w.rows := by
  unfold World.load
  dsimp only
  generalize (#[] : Array Nat) = places
  suffices ∀ (ks : List Nat) (x : World × Array Nat) f, (∀ x k, (f x k).1.rows = x.1.rows) →
      (ks.foldl f x).1.rows = x.1.rows from
    this _ _ _ fun ⟨w, places⟩ k => by dsimp only; split <;> rfl
  intro ks
  induction ks with
  | nil => exact fun _ _ _ => rfl
  | cons k ks ih => exact fun x f h => (ih _ f h).trans (h x k)

theorem start_together (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) (h0 : f.inputs = 0) :
    Together m (start f steps) (m.start f steps) :=
  have hf := func_good hm h
  have unset : ∀ j, stateOf f.entry j = .unset := fun j => Decidable.byContradiction fun hj => by
    have := (entry_input hj).1
    simp [h0] at this
  goOn (fs := []) (w := (World.load {} m).1) hf (func_entry hf) ⟨by simp, fun g hg => by
      cases List.mem_singleton.mp hg
      exact ⟨by simp [fill, Drip.fill], fun r hr => absurd (unset r) hr⟩, fun g hg => by
      cases List.mem_singleton.mp hg
      exact fun x y p _ _ _ hy => absurd (unset y) hy.1, by simp, fun g hg r _ _ hy _ => by
      cases List.mem_singleton.mp hg
      exact absurd (unset r) hy.1⟩ trivial ⟨by simp [load_rows], fun n vs _ h => by simp at h⟩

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
    | .error (.done vs cells rows) => ∃ xs w, m.after (m.start f steps) n = .error (.done xs w) ∧ ShowsAll cells vs xs ∧
        Fields cells rows w.rows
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
    | done xs w =>
      cases ex : after m (start f steps) n with
      | ok o => rw [ex] at hs; exact hs.elim
      | error e =>
        rw [ex] at hs
        cases e with
        | done vs cells rows => exact ⟨xs, w, rfl, hs⟩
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
  (match after m (start f 100) 100 with | .error (.done #[.plain (.int n)] _ _) => some n | _ => none,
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

/-! The same with maps, and with lists in records and optional values. Those that the check accepts show that a mark is set. -/

/-- It ends with how many items or keys are in register `r`, which `len` counts. -/
private def count (len : Op) (r : UInt8) (code : Array Ins) : Module :=
  { types := #[.int, .list 0, .map 0 0, .record 0, .opt 1], records := #[{ fields := #[1] }]
    funcs := #[{
      results := #[0], regs := #[2, 2, 0, 1, 1, 3, 4]
      code := code ++ #[{ op := len, a := 2, b := r }, { op := .Ret, a := 2 }] }] }

/-- Sets a key in the map `r`. -/
private def addKey (r : UInt8) : Array Ins := #[{ op := .Int, a := 2, k := 7 }, { op := .SetM, a := r, b := 2, c := 2 }]

private def movedMap := count .LenM 1 (#[{ op := .NewM, a := 0 }, { op := .Move, a := 1, b := 0 }] ++ addKey 0)
#guard movedMap.check && both movedMap == (some 0, some 0)

private def lentMap := count .LenM 1 (#[{ op := .NewM, a := 0 }, { op := .Lend, a := 1, b := 0 }] ++ addKey 0)
#guard !lentMap.check && both lentMap == (some 1, some 0)

private def goneMap := count .LenM 0 (#[{ op := .NewM, a := 0 }, { op := .Take, a := 1, b := 0 }] ++ addKey 1)
#guard !goneMap.check && both goneMap == (some 1, none)

-- A list goes into a field, and then its owner changes it.
private def inField := count .LenL 4 (#[{ op := .NewL, a := 3 }, { op := .New, a := 5, b := 3 }] ++ add 3 ++
  #[{ op := .GetF, a := 4, b := 5 }])
#guard inField.check && both inField == (some 0, some 0)

-- A list comes out of a field, and is changed.
private def fromField := count .LenL 4 (#[{ op := .NewL, a := 3 }, { op := .New, a := 5, b := 3 }, { op := .GetF, a := 3, b := 5 }] ++
  add 3 ++ #[{ op := .GetF, a := 4, b := 5 }])
#guard fromField.check && both fromField == (some 0, some 0)

private def optional := count .LenL 4 (#[{ op := .NewL, a := 4 }, { op := .NewL, a := 3 }, { op := .Some, a := 6, b := 3 }] ++
  add 3 ++ #[{ op := .JumpNil, a := 4, b := 6, k := 6 }])
#guard optional.check && both optional == (some 0, some 0)

/-! ## In-place mutation of a list or map owned by a record field -/

theorem Inv.changeFieldInPlace (h : Inv cells fs) (hc : cells[p]? = some c) (ho : c.owner = .field row k)
    (hi : ∀ v ∈ ys, Marked cells v) :
    Inv (cells.setIfInBounds p { c with keys, items := ys }) fs := by
  have hb : ∃ c, cells[p]? = some c ∧ c.owner ≠ .shared := ⟨c, hc, by rw [ho]; intro e; cases e⟩
  have bare : ∀ {q}, Bare (cells.setIfInBounds p { c with keys, items := ys }) q → Bare cells q := fun {q} hq => by
    by_cases e : p = q
    · subst e
      obtain ⟨d, hd, hreg⟩ := hq
      have hlt := (Array.getElem?_eq_some_iff.mp hc).1
      simp only [Array.getElem?_setIfInBounds, ite_true, hlt] at hd
      cases hd; rw [ho] at hreg; cases hreg
    · simpa only [Bare, Array.getElem?_setIfInBounds, e, ite_false] using hq
  have noReg : ∀ f ∈ fs, ∀ r, ¬ f.Reads r p := fun f hf r hr => by
    rcases h.regOwn f hf r p c hr hc with h1 | h1 <;> rw [ho] at h1 <;> cases h1
  refine ⟨fun q d hd v hv => ?_, fun f hf => ⟨(h.same f hf).1, fun r hr => ?_⟩,
    fun f hf x y q hq => h.alone f hf x y q (bare hq), h.apart.imp fun ha x y q hq => ha x y q (bare hq),
    fun f hf r q d hr hd => ?_⟩
  · rw [Array.getElem?_setIfInBounds] at hd
    split at hd
    · split at hd
      · cases hd; exact (hi v hv).other_unshared hb
      · cases hd
    · exact (h.inside q d hd v hv).other_unshared hb
  · obtain ⟨v, x, hv, hx, hs⟩ := (h.same f hf).2 r hr
    exact ⟨v, x, hv, hx, hs.other_unshared h.inside hb fun e => noReg f hf r ⟨hr, e ▸ hv⟩⟩
  · by_cases e : p = q
    · subst e; exact absurd hr (noReg f hf r)
    · rw [Array.getElem?_setIfInBounds, ite_eq_right e] at hd
      exact h.regOwn f hf r q d hr hd

theorem Fields.changeFieldInPlace (hr : Fields cells rows plain)
    (hi : ∀ (q : Nat) c, cells[q]? = some c → ∀ v ∈ c.items, Marked cells v)
    (hrow : rows[row]?.bind (·[k]?) = some (.ref p)) (hc : cells[p]? = some c) (ho : c.owner = .field row k)
    (hitems : ∀ v ∈ ys, Marked cells v) (hp : x.parts = some (keys, xs)) (hx : ShowsAll cells ys xs) :
    Fields (cells.setIfInBounds p { c with keys, items := ys }) rows
      (plain.modify row fun r => { r with fields := r.fields.setIfInBounds k x }) := by
  have hb : ∃ c, cells[p]? = some c ∧ c.owner ≠ .shared := ⟨c, hc, by rw [ho]; intro e; cases e⟩
  have hlt := (Array.getElem?_eq_some_iff.mp hc).1
  obtain ⟨vs0, hvs0, hvk0⟩ := Option.bind_eq_some_iff.mp hrow
  have otherField : ∀ {n j v}, (n ≠ row ∨ j ≠ k) → FieldVal cells n j v →
      v ≠ .ref p ∧ FieldVal (cells.setIfInBounds p { c with keys, items := ys }) n j v := by
    intro n j v hne hfv
    rcases hfv with hm | ⟨q, rfl, d, hd, hdo⟩
    · exact ⟨not_shared_ne hb hm, .inl (hm.other_unshared hb)⟩
    · have hpq : p ≠ q := fun e => by
        subst e; rw [hc] at hd; cases hd; rw [ho] at hdo
        cases hdo
        rcases hne with h1 | h2 <;> exact absurd rfl (by assumption)
      exact ⟨fun e => hpq (by cases e; rfl),
        .inr ⟨q, rfl, d, by simpa only [Array.getElem?_setIfInBounds, hpq, ite_false] using hd, hdo⟩⟩
  refine ⟨by simp [hr.1], fun n vs r hvs hpl => ?_⟩
  rw [Array.getElem?_modify] at hpl
  split at hpl
  · next en =>
    subst en
    obtain ⟨r0, hr0, rfl⟩ := Option.map_eq_some_iff.mp hpl
    obtain ⟨h1, h2⟩ := hr.2 row vs r0 hvs hr0
    rw [hvs0] at hvs; cases hvs
    refine ⟨⟨by simpa using h1.1, fun j v y hv hy => ?_⟩, fun j v hv => ?_⟩
    · rw [Array.getElem?_setIfInBounds] at hy
      by_cases ej : k = j
      · subst ej
        simp only [ite_true] at hy
        split at hy
        · cases hy
          rw [hvk0] at hv; cases hv
          refine .ref (c := { c with keys, items := ys }) (by simp [hlt]) hp hx.1 fun idx w z hw hz => ?_
          exact (hx.2 idx w z hw hz).other_unshared hi hb (not_shared_ne hb (hitems w (Array.mem_of_getElem? hw)))
        · cases hy
      · rw [ite_eq_right ej] at hy
        exact (h1.2 j v y hv hy).other_unshared hi hb (otherField (.inr (Ne.symm ej)) (h2 j v hv)).1
    · by_cases ej : k = j
      · subst ej
        rw [hvk0] at hv; cases hv
        exact .inr ⟨p, rfl, { c with keys, items := ys }, by simp [hlt], ho⟩
      · exact (otherField (.inr (Ne.symm ej)) (h2 j v hv)).2
  · next en =>
    obtain ⟨h1, h2⟩ := hr.2 n vs r hvs hpl
    refine ⟨⟨h1.1, fun j v y hv hy => ?_⟩, fun j v hv => (otherField (.inl (Ne.symm en)) (h2 j v hv)).2⟩
    exact (h1.2 j v y hv hy).other_unshared hi hb (otherField (.inl (Ne.symm en)) (h2 j v hv)).1

theorem Inv.freshField (h : Inv cells fs) (hi : ∀ v ∈ ys, Marked cells v) :
    Inv (cells.push ⟨.field row k, keys, ys⟩) fs :=
  h.keep keeps_push fun q c hc v hv => by
    rw [Array.getElem?_push] at hc
    split at hc
    · cases hc; exact (hi v hv).keep keeps_push
    · exact (h.inside q c hc v hv).keep keeps_push

/-- Plain-value counterpart of `State.mutField`, running the same mutation on `s.world.rows` in `Run`. -/
def _root_.Drip.State.mutField (s : Drip.State) (rec k : Nat) (op : CellOp) : Drip.Run Drip.State := do
  match ← s.record rec with
  | 0 => .error (.bug .NoRecord)
  | row + 1 =>
    let old ← Drip.need (s.world.rows[row]?.bind (·.fields[k]?))
    match op with
    | .setL idx val =>
      let n ← s.int idx
      let v ← s.get val
      match old with
      | .list xs =>
        match inside n xs.size with
        | some n => .ok { s with world := s.world.setField row k old (.list (xs.setIfInBounds n v)) }
        | none => .error (.bug .Range)
      | _ => .error .wrong
    | .push val =>
      let v ← s.get val
      match old with
      | .list xs => .ok { s with world := s.world.setField row k old (.list (xs.push v)) }
      | _ => .error .wrong
    | .insert idx val =>
      let n ← s.int idx
      let v ← s.get val
      match old with
      | .list xs =>
        let s ← s.useSteps (xs.size / 64)
        match inside n (xs.size + 1) with
        | some n => .ok { s with world := s.world.setField row k old (.list (xs.insertIdxIfInBounds n v)) }
        | none => .error (.bug .Range)
      | _ => .error .wrong
    | .append other =>
      let ys ← s.list other
      match old with
      | .list xs =>
        let s ← s.useSteps (ys.size / 64)
        .ok { s with world := s.world.setField row k old (.list (xs ++ ys)) }
      | _ => .error .wrong
    | .removeL idx =>
      let n ← s.int idx
      match old with
      | .list xs =>
        let s ← s.useSteps (xs.size / 64)
        match inside n xs.size with
        | some n => .ok { s with world := s.world.setField row k old (.list (xs.eraseIdxIfInBounds n)) }
        | none => .error (.bug .Range)
      | _ => .error .wrong
    | .setM key val =>
      let key ← s.key key
      let v ← s.get val
      match old with
      | .map xs =>
        let new := match findKey xs key with
          | some n => xs.setIfInBounds n (key, v)
          | none => xs.push (key, v)
        .ok { s with world := s.world.setField row k old (.map new) }
      | _ => .error .wrong
    | .removeM key =>
      let key ← s.key key
      match old with
      | .map xs =>
        let s ← s.useSteps (xs.size / 64)
        let new := match findKey xs key with
          | some n => xs.eraseIdxIfInBounds n
          | none => xs
        .ok { s with world := s.world.setField row k old (.map new) }
      | _ => .error .wrong

/-- Whether the registers read by a `CellOp` are set in `st`. -/
def CellOp.ready (st : States) : CellOp → Bool
  | .setL idx val | .insert idx val | .setM idx val => isSet st idx && isSet st val
  | .push val | .append val | .removeL val | .removeM val => isSet st val

theorem same_changeField {w : World} {x old : Value} (hf : m.checkFunc func = true)
    (hknown : (m.known func)[pc]? = some (some st))
    (hw : Waits m func.results stack stack' fs) (hr : Fields cells rows w.rows) (h : Inv cells (⟨st, regs, vals⟩ :: fs))
    (hrow : rows[row]?.bind (·[k]?) = some (.ref p)) (hc : cells[p]? = some c)
    (hi : ∀ v ∈ ys, Marked cells v) (he : x.parts = some (keys, xs)) (hx : ShowsAll cells ys xs) :
    Both (Together m)
      (State.changeField ⟨func, pc, regs, stack, depth, steps, cells, rows⟩ row k kept ys keys)
      (.ok ⟨func, pc, vals, stack', depth, steps, w.setField row k old x, places, false⟩) := by
  simp only [State.changeField, hrow, hc]
  split
  · next hcond =>
    simp only [Bool.and_eq_true, Bool.not_eq_true', beq_iff_eq] at hcond
    exact ⟨rfl, rfl, rfl, rfl, rfl, hf, st, fs, hknown, h.changeFieldInPlace hc hcond.2 hi, hw,
      hr.changeFieldInPlace h.inside hrow hc hcond.2 hi he hx⟩
  · have hsh : Keeps cells (share cells (.ref p)) := keeps_share
    have e : c.items.foldl share (share cells (.ref p)) = share cells (.ref p) := by
      rw [← Array.foldl_toList]
      exact share_all fun v hv => (h.inside p c hc v (Array.mem_toList_iff.mp hv)).keep hsh
    rw [e]
    have hsz : (share cells (.ref p)).size = cells.size := by unfold share; simp
    have hhi : ∀ v ∈ ys, Marked (share cells (.ref p)) v := fun v hv => (hi v hv).keep hsh
    have hk : Keeps cells ((share cells (.ref p)).push ⟨.field row k, keys, ys⟩) := hsh.trans keeps_push
    have hnewCell : ((share cells (.ref p)).push ⟨.field row k, keys, ys⟩)[cells.size]? = some ⟨.field row k, keys, ys⟩ := by
      rw [← hsz]; simp
    have hnew : Shows ((share cells (.ref p)).push ⟨.field row k, keys, ys⟩) (.ref cells.size) x :=
      .ref hnewCell he hx.1 fun j v y hv hy => (hx.2 j v y hv hy).keep hk
    have hfv : FieldVal ((share cells (.ref p)).push ⟨.field row k, keys, ys⟩) row k (.ref cells.size) :=
      .inr ⟨cells.size, rfl, ⟨.field row k, keys, ys⟩, hnewCell, rfl⟩
    exact ⟨rfl, rfl, rfl, rfl, rfl, hf, st, fs, hknown, h.share.freshField hhi, hw, (hr.keep hk).set hnew hfv⟩

theorem same_fieldList {cells : Cells} {rows : Array (Array Val)} {plain : Array Row} {row k : Nat} {old : Value} {xs : Array Value}
    (hr : Fields cells rows plain) (hrow : plain[row]?.bind (·.fields[k]?) = some old)
    (hlist : old = .list xs) :
    ∃ (p : Nat) (c : Cell), rows[row]?.bind (·[k]?) = some (.ref p) ∧ cells[p]? = some c ∧ c.keys = none ∧
      ShowsAll cells c.items xs := by
  obtain ⟨r, h1, h2⟩ := Option.bind_eq_some_iff.mp hrow
  have hlt : row < rows.size := hr.1 ▸ (Array.getElem?_eq_some_iff.mp h1).1
  obtain ⟨hall, _⟩ := hr.2 row _ r (Array.getElem?_eq_getElem hlt) h1
  have hlt' : k < rows[row].size := hall.1 ▸ (Array.getElem?_eq_some_iff.mp h2).1
  have hsh := hall.2 k _ old (Array.getElem?_eq_getElem hlt') h2
  rw [hlist] at hsh
  generalize hv : rows[row][k] = v at hsh
  cases hsh with
  | plain h => cases h
  | ref hc hp hsz hi =>
    obtain ⟨e1, e2⟩ := Prod.mk.inj (Option.some.inj hp)
    subst e2
    exact ⟨_, _, by simp [Array.getElem?_eq_getElem hlt, Array.getElem?_eq_getElem hlt', hv], hc, e1.symm, hsz, hi⟩

theorem same_fieldMap {cells : Cells} {rows : Array (Array Val)} {plain : Array Row} {row k : Nat} {old : Value} {xs : Array (Key × Value)}
    (hr : Fields cells rows plain) (hrow : plain[row]?.bind (·.fields[k]?) = some old)
    (hmap : old = .map xs) :
    ∃ (p : Nat) (c : Cell), rows[row]?.bind (·[k]?) = some (.ref p) ∧ cells[p]? = some c ∧ c.keys = some (xs.map (·.1)) ∧
      ShowsAll cells c.items (xs.map (·.2)) := by
  obtain ⟨r, h1, h2⟩ := Option.bind_eq_some_iff.mp hrow
  have hlt : row < rows.size := hr.1 ▸ (Array.getElem?_eq_some_iff.mp h1).1
  obtain ⟨hall, _⟩ := hr.2 row _ r (Array.getElem?_eq_getElem hlt) h1
  have hlt' : k < rows[row].size := hall.1 ▸ (Array.getElem?_eq_some_iff.mp h2).1
  have hsh := hall.2 k _ old (Array.getElem?_eq_getElem hlt') h2
  rw [hmap] at hsh
  generalize hv : rows[row][k] = v at hsh
  cases hsh with
  | plain h => cases h
  | ref hc hp hsz hi =>
    obtain ⟨e1, e2⟩ := Prod.mk.inj (Option.some.inj hp)
    subst e2
    exact ⟨_, _, by simp [Array.getElem?_eq_getElem hlt, Array.getElem?_eq_getElem hlt', hv], hc, e1.symm, hsz, hi⟩

/-- **Mutating a list or map in a record field in place when only that field owns it and no note keeps the old value (`kept = false`)
gives the exact same result as plain immutable values, for all seven list and map mutations.** -/
theorem mutField_same (h : Together m o s) (hrec : ∀ st, (m.known o.func)[o.pc]? = some (some st) → isSet st rec = true)
    (hop : ∀ st, (m.known o.func)[o.pc]? = some (some st) → op.ready st = true) (kept : Bool) :
    Both (Together m) (o.mutField rec k kept op) (s.mutField rec k op) := by
  obtain ⟨func, pc, regs, stack, depth, steps, cells, rows⟩ := o
  obtain ⟨func', pc', vals, stack', depth', steps', w, places, quiet⟩ := s
  obtain ⟨e1, e2, e3, e4, e5, hf, st, fs, hknown, h, hw, hr⟩ := h
  dsimp only at e1 e2 e3 e4 e5 hf hknown h hw hr hrec hop
  subst e1 e2 e3 e4 e5
  have hrec := hrec st hknown
  have hop := hop st hknown
  have hs := h.same _ (.head _)
  unfold State.mutField Drip.State.mutField
  refine (same_record hs hrec).bind fun n _ e => ?_
  subst e
  cases n with
  | zero => exact .bug
  | succ row =>
    dsimp only
    cases hold : w.rows[row]?.bind (·.fields[k]?) with
    | none => simp only [Drip.need]; exact .wrong
    | some old =>
      simp only [Drip.need, ok_bind]
      cases op with
      | setL idx val =>
        simp only [CellOp.ready, Bool.and_eq_true] at hop
        refine (same_int hs hop.1).bind fun n _ e => (same_get hs hop.2).bind fun v x ⟨_, _, hv⟩ => ?_
        subst e
        cases old with
        | list xs =>
          obtain ⟨p, c, hrow, hc, _, hx⟩ := same_fieldList hr hold rfl
          simp only [State.fieldList, hrow, hc, ok_bind, show c.items.size = xs.size from hx.1]
          cases inside n xs.size with
          | none => exact rfl
          | some idx =>
            obtain ⟨c', hc', _⟩ := keeps_share (v := v) p c hc
            refine same_changeField hf hknown hw (hr.keep keeps_share) h.share hrow hc' (fun w hw' => ?_) rfl
              ((hx.keep keeps_share).set (hv.keep keeps_share))
            rcases mem_set hw' with hw' | hw'
            · exact (h.inside p c hc w hw').keep keeps_share
            · subst hw'; exact share_marks hv
        | _ => exact .wrong
      | push val =>
        refine (same_get hs hop).bind fun v x ⟨_, _, hv⟩ => ?_
        cases old with
        | list xs =>
          obtain ⟨p, c, hrow, hc, _, hx⟩ := same_fieldList hr hold rfl
          simp only [State.fieldList, hrow, hc, ok_bind]
          obtain ⟨c', hc', _⟩ := keeps_share (v := v) p c hc
          refine same_changeField hf hknown hw (hr.keep keeps_share) h.share hrow hc' (fun w hw' => ?_) rfl
            ((hx.keep keeps_share).push (hv.keep keeps_share))
          rcases Array.mem_push.mp hw' with hw' | hw'
          · exact (h.inside p c hc w hw').keep keeps_share
          · subst hw'; exact share_marks hv
        | _ => exact .wrong
      | insert idx val =>
        simp only [CellOp.ready, Bool.and_eq_true] at hop
        refine (same_int hs hop.1).bind fun n _ e => (same_get hs hop.2).bind fun v x ⟨_, _, hv⟩ => ?_
        subst e
        cases old with
        | list xs =>
          obtain ⟨p, c, hrow, hc, _, hx⟩ := same_fieldList hr hold rfl
          simp only [State.fieldList, hrow, hc, ok_bind, show c.items.size = xs.size from hx.1]
          refine same_steps rfl fun _ => ?_
          cases inside n (xs.size + 1) with
          | none => exact rfl
          | some idx =>
            obtain ⟨c', hc', _⟩ := keeps_share (v := v) p c hc
            refine same_changeField hf hknown hw (hr.keep keeps_share) h.share hrow hc' (fun w hw' => ?_) rfl
              ((hx.keep keeps_share).insert (hv.keep keeps_share))
            rcases mem_insert hw' with hw' | hw'
            · exact (h.inside p c hc w hw').keep keeps_share
            · subst hw'; exact share_marks hv
        | _ => exact .wrong
      | append other =>
        refine (same_list hs hop).bind fun ⟨q, d⟩ ys ⟨_, hd, _, hy⟩ => ?_
        dsimp only at hd hy
        cases old with
        | list xs =>
          obtain ⟨p, c, hrow, hc, _, hx⟩ := same_fieldList hr hold rfl
          simp only [State.fieldList, hrow, hc, ok_bind, show d.items.size = ys.size from hy.1]
          refine same_steps rfl fun _ => ?_
          by_cases hemp : d.items.isEmpty
          · have hy0 : ys = #[] := Array.eq_empty_of_size_eq_zero (by have := hy.1; simp_all)
            simp only [hemp, ite_true, hy0, Array.append_empty]
            obtain ⟨r0, h1, h2⟩ := Option.bind_eq_some_iff.mp hold
            have hsame : (w.setField row k (.list xs) (.list xs)).rows = w.rows := by
              apply Array.ext_getElem?
              intro j
              simp only [World.setField, Array.getElem?_modify]
              split
              · next ej =>
                subst ej; rw [h1, Option.map_some]
                congr 1
                cases r0
                simp only [Row.mk.injEq, true_and, and_true]
                apply Array.ext_getElem?
                intro col
                rw [Array.getElem?_setIfInBounds]
                split
                · next ec => subst ec; rw [ite_eq_left (Array.getElem?_eq_some_iff.mp h2).1, h2]
                · rfl
              · rfl
            cases kept with
            | false =>
              simp only [Bool.false_eq_true, ite_false]
              exact ⟨rfl, rfl, rfl, rfl, rfl, hf, st, fs, hknown, h, hw, hsame ▸ hr⟩
            | true =>
              simp only [ite_true]
              exact ⟨rfl, rfl, rfl, rfl, rfl, hf, st, fs, hknown, h.share (v := .ref p), hw, hsame ▸ hr.keep (keeps_share (v := .ref p))⟩
          · simp only [hemp, Bool.false_eq_true, ite_false]
            refine same_changeField hf hknown hw hr h hrow hc (fun w hw' => ?_) rfl (hx.append hy)
            rcases Array.mem_append.mp hw' with hw' | hw'
            · exact h.inside p c hc w hw'
            · exact h.inside q d hd w hw'
        | _ => exact .wrong
      | removeL idx =>
        refine (same_int hs hop).bind fun n _ e => ?_
        subst e
        cases old with
        | list xs =>
          obtain ⟨p, c, hrow, hc, _, hx⟩ := same_fieldList hr hold rfl
          simp only [State.fieldList, hrow, hc, ok_bind, show c.items.size = xs.size from hx.1]
          refine same_steps rfl fun _ => ?_
          cases inside n xs.size with
          | none => exact rfl
          | some idx =>
            exact same_changeField hf hknown hw hr h hrow hc (fun w hw' => h.inside p c hc w (mem_erase hw')) rfl hx.erase
        | _ => exact .wrong
      | setM key val =>
        simp only [CellOp.ready, Bool.and_eq_true] at hop
        refine (same_key hs hop.1).bind fun key _ e => (same_get hs hop.2).bind fun v x ⟨_, _, hv⟩ => ?_
        subst e
        cases old with
        | map xs =>
          obtain ⟨p, c, hrow, hc, hkeys, hx⟩ := same_fieldMap hr hold rfl
          simp only [State.fieldMap, State.fieldList, hrow, hc, hkeys, ok_bind, find_key]
          obtain ⟨c', hc', _⟩ := keeps_share (v := v) p c hc
          cases hn : findKey xs key with
          | none =>
            refine same_changeField hf hknown hw (hr.keep keeps_share) h.share hrow hc' (fun w hw' => ?_)
              (by simp [Value.parts]) ((hx.keep keeps_share).push (hv.keep keeps_share))
            rcases Array.mem_push.mp hw' with hw' | hw'
            · exact (h.inside p c hc w hw').keep keeps_share
            · subst hw'; exact share_marks hv
          | some idx =>
            obtain ⟨_, h1, _⟩ := find_there hn
            refine same_changeField hf hknown hw (hr.keep keeps_share) h.share hrow hc' (fun w hw' => ?_)
              (by simp only [Value.parts, keys_set h1, Array.map_setIfInBounds]) ((hx.keep keeps_share).set (hv.keep keeps_share))
            rcases mem_set hw' with hw' | hw'
            · exact (h.inside p c hc w hw').keep keeps_share
            · subst hw'; exact share_marks hv
        | _ => exact .wrong
      | removeM key =>
        refine (same_key hs hop).bind fun key _ e => ?_
        subst e
        cases old with
        | map xs =>
          obtain ⟨p, c, hrow, hc, hkeys, hx⟩ := same_fieldMap hr hold rfl
          simp only [State.fieldMap, State.fieldList, hrow, hc, hkeys, ok_bind, find_key,
            show c.items.size = xs.size by simpa using hx.1]
          refine same_steps rfl fun _ => ?_
          cases hn : findKey xs key with
          | none =>
            obtain ⟨r0, h1, h2⟩ := Option.bind_eq_some_iff.mp hold
            have hsame : (w.setField row k (.map xs) (.map xs)).rows = w.rows := by
              apply Array.ext_getElem?
              intro j
              simp only [World.setField, Array.getElem?_modify]
              split
              · next ej =>
                subst ej; rw [h1, Option.map_some]
                congr 1
                cases r0
                simp only [Row.mk.injEq, true_and, and_true]
                apply Array.ext_getElem?
                intro col
                rw [Array.getElem?_setIfInBounds]
                split
                · next ec => subst ec; rw [ite_eq_left (Array.getElem?_eq_some_iff.mp h2).1, h2]
                · rfl
              · rfl
            cases kept with
            | false =>
              simp only [Bool.false_eq_true, ite_false]
              exact ⟨rfl, rfl, rfl, rfl, rfl, hf, st, fs, hknown, h, hw, hsame ▸ hr⟩
            | true =>
              simp only [ite_true]
              exact ⟨rfl, rfl, rfl, rfl, rfl, hf, st, fs, hknown, h.share (v := .ref p), hw, hsame ▸ hr.keep (keeps_share (v := .ref p))⟩
          | some idx =>
            exact same_changeField hf hknown hw hr h hrow hc (fun w hw' => h.inside p c hc w (mem_erase hw'))
              (by simp only [Value.parts, map_erase]) hx.erase
        | _ => exact .wrong

/-- When `kept = true` (the engine records an undo note holding `old`), `changeField` always marks `old` shared and never
mutates it in place, so the note continues to show the exact pre-change value. -/
theorem changeField_note (hrow : o.rows[row]?.bind (·[k]?) = some old) (hsh : Shows o.cells old x)
    (h : o.changeField row k true ys keys = .ok o') :
    Keeps o.cells o'.cells ∧ Marked o'.cells old ∧ Shows o'.cells old x := by
  unfold State.changeField at h
  rw [hrow] at h
  cases old with
  | ref p =>
    dsimp only at h
    cases hc : o.cells[p]? with
    | none => rw [hc] at h; cases h
    | some c =>
      rw [hc] at h
      simp only [Bool.not_true, Bool.false_and, Bool.false_eq_true, ite_false, Except.ok.injEq] at h
      subst h
      have hk : Keeps o.cells ((c.items.foldl share (share o.cells (.ref p))).push ⟨.field row k, keys, ys⟩) := by
        rw [← Array.foldl_toList]
        exact keeps_share.trans (keeps_shares.trans keeps_push)
      have hm : Marked ((c.items.foldl share (share o.cells (.ref p))).push ⟨.field row k, keys, ys⟩) (.ref p) := by
        rw [← Array.foldl_toList]
        exact (share_marks hsh).keep (keeps_shares.trans keeps_push)
      exact ⟨hk, hm, hsh.keep hk⟩
  | _ => cases h

/-! Without each rule for in-place field mutation, someone sees a change that isn't theirs:
1. If `GetF` doesn't mark a field-owned list shared, mutating the field in place changes what the register holds.
2. If `changeField` mutates in place when `kept = true`, an undo note holding the old list sees the new item.
3. If `changeField` ignores which field owns the list, mutating field 1 changes field 0. -/

/-- A state with one record (row 0) whose two fields both start at list 0 (owned by field `(0, 0)`), and register 0 holds
record 1, register 1 holds int 7. -/
private def fieldState (cells : Cells) (rows : Array (Array Val)) : State :=
  { func := { regs := #[0, 1] }, regs := #[.plain (.record 1), .plain (.int 7)], steps := 10, cells, rows }

-- Rule 1: `GetF` marks shared, so a subsequent `mutField` copies instead of mutating what was read.
private def readThenMut (markOnRead : Bool) : Option Nat :=
  let s0 := fieldState #[{ owner := .field 0 0, items := #[] }] #[#[.ref 0]]
  let s1 := if markOnRead then { s0 with cells := share s0.cells (.ref 0) } else s0
  match s1.mutField 0 0 false (.push 1) with
  | .ok s2 => s2.cells[0]?.map (·.items.size)
  | .error _ => none

#guard readThenMut false == some 1
#guard readThenMut true == some 0

-- Rule 2: `kept = true` forces a copy so the undo note (at cell 0) stays empty; `kept = false` mutates cell 0 in place.
private def noteThenMut (kept : Bool) : Option Nat :=
  let s0 := fieldState #[{ owner := .field 0 0, items := #[] }] #[#[.ref 0]]
  match s0.mutField 0 0 kept (.push 1) with
  | .ok s1 => s1.cells[0]?.map (·.items.size)
  | .error _ => none

#guard noteThenMut false == some 1
#guard noteThenMut true == some 0

-- Rule 3: a list owned by field `(0, 0)` is NOT mutated in place when changed through field `(0, 1)`.
private def wrongFieldMut : Option Nat :=
  let s0 := fieldState #[{ owner := .field 0 0, items := #[] }] #[#[.ref 0, .ref 0]]
  match s0.mutField 0 1 false (.push 1) with
  | .ok s1 => s1.cells[0]?.map (·.items.size)
  | .error _ => none

#guard wrongFieldMut == some 0

end Drip.Share
