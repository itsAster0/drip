import Drip.Run

/-! A module that passes the check never reaches `End.wrong`, and each register that the check says is set holds a value of its
type.

`Good` is what stays true. `step_good` says that one step keeps it, and `run_good` that the end is good as well. Nothing here
depends on how the check found the states, only on its last test that they fit (`checkKnown`). -/

namespace Drip

variable {m : Module} {last : Array UInt16} {s : State} {f : Func} {st : States}

/-! ## What is true of a good state -/

/-- The value has the type. A row counts by the record it was made for. -/
inductive Has (m : Module) (rows : Array Row) : Value → Ty → Prop where
  | int : Has m rows (.int n) .int
  | num : Has m rows (.num x) .num
  | bool : Has m rows (.bool b) .bool
  | text : Has m rows (.text t) .text
  | list : (∀ item, m.ty t = some item → ∀ x ∈ xs, Has m rows x item) → Has m rows (.list xs) (.list t)
  | map : (∀ key, m.ty k = some key → ∀ x ∈ xs, Has m rows x.1.value key) →
      (∀ value, m.ty v = some value → ∀ x ∈ xs, Has m rows x.2 value) → Has m rows (.map xs) (.map k v)
  | zeroRow : Has m rows (.record 0) (.record r)
  | row : rows[n]? = some row → row.record = r → Has m rows (.record (n + 1)) (.record r)
  | nil : Has m rows .nil (.opt t)
  | some : (∀ value, m.ty t = some value → Has m rows x value) → Has m rows (.some x) (.opt t)

/-- The fields of a row: as many as there are types, and each of its type. -/
def Fields (m : Module) (rows : Array Row) (types : Array UInt16) (values : Array Value) : Prop :=
  types.size = values.size ∧
  ∀ (j : Nat) t type v, types[j]? = some t → m.ty t = some type → values[j]? = some v → Has m rows v type

/-- Registers: each one that is set holds a value of its type. -/
def Regs (m : Module) (rows : Array Row) (f : Func) (st : States) (values : Array Value) : Prop :=
  f.regs.size = values.size ∧
  ∀ (j : Nat) type v, stateOf st j ≠ .unset → m.reg f j = some type → values[j]? = some v → Has m rows v type

def RowsGood (m : Module) (rows : Array Row) : Prop :=
  ∀ (n : Nat) (row : Row), rows[n]? = some row →
    ∃ types, m.records[row.record.toNat]? = some types ∧ Fields m rows types row.fields

/-- As many values as types, and each of its type. -/
def Results (m : Module) (rows : Array Row) (types : Array UInt16) (values : Array Value) : Prop :=
  values.size = types.size ∧
  ∀ (j : Nat) v, values[j]? = some v → ∃ type, types[j]?.bind m.ty = some type ∧ Has m rows v type

/-- The functions that wait. `results` are those of the function above them, and `last` those of function 0. The results come
to a place where they have the right types, and the states after the call fit what the check knows there. -/
def StackGood (m : Module) (rows : Array Row) (last : Array UInt16) : Array UInt16 → List Frame → Prop
  | results, [] => results = last
  | results, w :: rest =>
    m.checkFunc w.func = true ∧ w.regs.size < w.func.regs.size ∧
    m.checkSpan w.func w.regs.size results results.size = true ∧
    (∃ st, fits (m.known w.func) (w.pc + 1) (callState st w.regs.size results.size) = true ∧
      ∀ (j : Nat) type v, stateOf st j ≠ .unset → m.reg w.func j = some type → w.regs[j]? = some v → Has m rows v type) ∧
    StackGood m rows last w.func.results rest

/-- All but the place in the code: the registers have the states `st`. -/
structure Fine (m : Module) (last : Array UInt16) (st : States) (s : State) : Prop where
  func : m.checkFunc s.func = true
  regs : Regs m s.rows s.func st s.regs
  stack : StackGood m s.rows last s.func.results s.stack
  rows : RowsGood m s.rows

/-- The registers have the states that the check knows at this instruction. -/
def Good (m : Module) (last : Array UInt16) (s : State) : Prop :=
  ∃ st, (m.known s.func)[s.pc]? = some (some st) ∧ Fine m last st s

/-- Never `wrong`, and the results have the types that function 0 promised. -/
def EndGood (m : Module) (last : Array UInt16) : End → Prop
  | .wrong => False
  | .bug _ => True
  | .done results rows => Results m rows last results

/-- Either `P` holds for the result, or it ends in a good way. -/
def Ok (m : Module) (last : Array UInt16) (x : Run α) (P : α → Prop) : Prop :=
  match x with
  | .ok a => P a
  | .error e => EndGood m last e

theorem Ok.bind {x : Run α} {f : α → Run β} (hx : Ok m last x P) (hf : ∀ a, P a → Ok m last (f a) Q) :
    Ok m last (x >>= f) Q := by
  cases x with
  | ok a => exact hf a hx
  | error e => exact hx

theorem Ok.need {x : Option α} (h : x = some a) : Ok m last (need x) (· = a) := by subst h; rfl

theorem Ok.whole : Ok m last (whole n) fun _ => True := by
  unfold Drip.whole; dsimp only; split <;> trivial

theorem Ok.floor : Ok m last (floor x) fun _ => True := by
  unfold Drip.floor; dsimp only; split <;> trivial

/-- Steps are used, or it's `Bug.Time`. Nothing else changes. -/
theorem Ok.useSteps {k : State → Run β} (h : ∀ steps, Ok m last (k { s with steps }) Q) :
    Ok m last (s.useSteps n >>= k) Q := by
  unfold State.useSteps
  split
  · exact h _
  · trivial

theorem Ok.fold {g : β → α → Run β} : ∀ {xs : List α} {start : β},
    (∀ x ∈ xs, ∀ sum, Ok m last (g sum x) fun _ => True) → Ok m last (xs.foldlM g start) fun _ => True
  | [], _, _ => trivial
  | x :: xs, start, h => by
    rw [List.foldlM_cons]
    exact (h x (.head _) start).bind fun _ _ => Ok.fold fun y hy => h y (.tail _ hy)

theorem Ok.each {g : α → Run β} : ∀ {xs : List α},
    (∀ x ∈ xs, Ok m last (g x) fun _ => True) → Ok m last (xs.mapM g) fun _ => True
  | [], _ => trivial
  | x :: xs, h => by
    rw [List.mapM_cons]
    exact (h x (.head _)).bind fun _ _ => (Ok.each fun y hy => h y (.tail _ hy)).bind fun _ _ => trivial

/-! ## Rows only grow -/

def Grows (rows rows' : Array Row) : Prop :=
  ∀ (n : Nat) (row : Row), rows[n]? = some row → ∃ row' : Row, rows'[n]? = some row' ∧ row'.record = row.record

theorem Has.grow (g : Grows rows rows') (h : Has m rows v type) : Has m rows' v type := by
  induction h with
  | int => exact .int
  | num => exact .num
  | bool => exact .bool
  | text => exact .text
  | list _ ih => exact .list ih
  | map _ _ ihk ihv => exact .map ihk ihv
  | zeroRow => exact .zeroRow
  | row h hr => obtain ⟨row', h', hr'⟩ := g _ _ h; exact .row h' (hr'.trans hr)
  | nil => exact .nil
  | some _ ih => exact .some ih

theorem Fields.grow (g : Grows rows rows') (h : Fields m rows types values) : Fields m rows' types values :=
  ⟨h.1, fun j t type v ht hty hv => (h.2 j t type v ht hty hv).grow g⟩

theorem Regs.grow (g : Grows rows rows') (h : Regs m rows f st values) : Regs m rows' f st values :=
  ⟨h.1, fun j type v hs ht hv => (h.2 j type v hs ht hv).grow g⟩

theorem StackGood.grow (g : Grows rows rows') :
    ∀ {results stack}, StackGood m rows last results stack → StackGood m rows' last results stack
  | _, [], h => h
  | _, _ :: _, ⟨hf, ha, hs, ⟨st, hk, hr⟩, rest⟩ =>
    ⟨hf, ha, hs, ⟨st, hk, fun j type v hj ht hv => (hr j type v hj ht hv).grow g⟩, StackGood.grow g rest⟩

/-! ## States -/

theorem isSet_iff : isSet st r = true ↔ stateOf st r ≠ .unset := by simp [isSet]

theorem isOwned_iff : isOwned st r = true ↔ stateOf st r = .owned := by simp [isOwned]

theorem owned_set (h : isOwned st r = true) : isSet st r = true := by
  rw [isSet_iff, isOwned_iff.mp h]; simp

/-- What is set after another register was set was set before. -/
theorem setState_other (hne : r ≠ j) (h : stateOf (setState st r new) j ≠ .unset) :
    stateOf st j ≠ .unset := by
  intro e
  apply h
  simp only [stateOf, setState, Array.getD_eq_getD_getElem?, Array.getElem?_setIfInBounds, hne, ite_false,
    Array.getElem?_map] at e ⊢
  cases hj : st[j]? with
  | none => rfl
  | some x => simp only [hj, Option.getD_some] at e; subst e; simp

theorem setState_unset (hlt : r < st.size) : stateOf (setState st r .unset) r = .unset := by
  simp [stateOf, setState, Array.getD_eq_getD_getElem?, hlt]

theorem callState_kept {st : States} {a count j : Nat} (hj : j < a) (h : stateOf (callState st a count) j ≠ .unset) :
    stateOf st j ≠ .unset := by
  intro e
  apply h
  simp only [stateOf, callState, Array.getD_eq_getD_getElem?, Array.getElem?_mapIdx] at e ⊢
  cases hx : st[j]? with
  | none => rfl
  | some x => simp only [hx, Option.getD_some] at e; subst e; simp [hj, keptState]

theorem callState_after {st : States} {a count j : Nat} (hj : a + count ≤ j) :
    stateOf (callState st a count) j = .unset := by
  simp only [stateOf, callState, Array.getD_eq_getD_getElem?, Array.getElem?_mapIdx]
  cases st[j]? with
  | none => rfl
  | some x => simp [show ¬ j < a by omega, show ¬ j < a + count by omega]

/-! ## Registers -/

theorem all_true : ∀ {n : Nat} {p : (i : Nat) → i < n → Bool}, Nat.all n p = true → ∀ i h, p i h = true
  | 0, _, _, _, h => absurd h (Nat.not_lt_zero _)
  | n + 1, p, hp, i, h => by
    rw [Nat.all, Bool.and_eq_true] at hp
    rcases Nat.lt_succ_iff_lt_or_eq.mp h with h' | h'
    · exact all_true hp.1 i h'
    · subst h'; exact hp.2

theorem reg_some (h : m.reg f r = some type) : ∃ t, f.regs[r]? = some t ∧ m.ty t = some type := by
  simpa [Module.reg, Option.bind_eq_some_iff] using h

/-- Of each instruction that is known, the states that it leaves fit what is known where it leads. -/
theorem fits_regs (h : fits known k new = true) (hr : Regs m rows f new values) :
    ∃ old, known[k]? = some (some old) ∧ Regs m rows f old values := by
  unfold fits at h
  split at h
  · next old hk =>
    refine ⟨old, hk, hr.1, fun j type v hs ht hv => hr.2 j type v (fun e => hs ?_) ht hv⟩
    by_cases hj : j < old.size
    · have := all_true h j hj
      simp only [Bool.or_eq_true, beq_iff_eq] at this
      rcases this with h | h
      · exact h
      · exact h.trans e
    · simp [stateOf, Array.getD, hj]
  · cases h

theorem Regs.get (h : Regs m rows f st values) (hs : isSet st r = true) (hr : m.reg f r = some type) :
    ∃ v, values[r]? = some v ∧ Has m rows v type := by
  obtain ⟨t, ht, _⟩ := reg_some hr
  have hlt : r < values.size := h.1 ▸ (Array.getElem?_eq_some_iff.mp ht).1
  exact ⟨values[r], Array.getElem?_eq_getElem hlt, h.2 r type _ (isSet_iff.mp hs) hr (Array.getElem?_eq_getElem hlt)⟩

/-- A register gets a value of its type, or holds nothing. -/
theorem Regs.set (h : Regs m rows f st values)
    (hv : new = .unset ∨ ∀ type, m.reg f r = some type → Has m rows v type) :
    Regs m rows f (setState st r new) (values.setIfInBounds r v) := by
  refine ⟨by simpa using h.1, fun j type w hs ht hw => ?_⟩
  rw [Array.getElem?_setIfInBounds] at hw
  split at hw
  · next e =>
    subst e
    split at hw
    · cases hw
      rcases hv with e | hv
      · subst e
        by_cases hlt : r < st.size
        · exact absurd (setState_unset hlt) hs
        · exact absurd (by simp [stateOf, setState, Array.getD, hlt]) hs
      · exact hv type ht
    · cases hw
  · next hne => exact h.2 j type w (setState_other hne hs) ht hw

/-- A register that stays as it is for the check gets another value of its type. -/
theorem Regs.update (h : Regs m rows f st values) (hv : ∀ type, m.reg f r = some type → Has m rows v type) :
    Regs m rows f st (values.setIfInBounds r v) := by
  refine ⟨by simpa using h.1, fun j type w hs ht hw => ?_⟩
  rw [Array.getElem?_setIfInBounds] at hw
  split at hw
  · next e =>
    subst e
    split at hw
    · cases hw; exact hv type ht
    · cases hw
  · exact h.2 j type w hs ht hw

theorem Has.isThere (h : Has m rows v type) : v.isThere = true := by cases h <;> rfl

namespace Fine

theorem get (g : Fine m last st s) (hs : isSet st r.toNat = true) (h : m.reg s.func r.toNat = some type) :
    Ok m last (s.get r) fun v => Has m s.rows v type := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  simpa [State.get, hv, Ok, ht.isThere] using ht

theorem int (g : Fine m last st s) (hs : isSet st r.toNat = true) (h : m.reg s.func r.toNat = some .int) :
    Ok m last (s.int r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; simp [State.int, hv, Ok]

theorem num (g : Fine m last st s) (hs : isSet st r.toNat = true) (h : m.reg s.func r.toNat = some .num) :
    Ok m last (s.num r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; simp [State.num, hv, Ok]

theorem bool (g : Fine m last st s) (hs : isSet st r.toNat = true) (h : m.reg s.func r.toNat = some .bool) :
    Ok m last (s.bool r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; simp [State.bool, hv, Ok]

theorem text (g : Fine m last st s) (hs : isSet st r.toNat = true) (h : m.reg s.func r.toNat = some .text) :
    Ok m last (s.text r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; simp [State.text, hv, Ok]

theorem record (g : Fine m last st s) (hs : isSet st r.toNat = true) (h : m.reg s.func r.toNat = some (.record k)) :
    Ok m last (s.record r) fun row => Has m s.rows (.record row) (.record k) := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht <;> simp only [State.record, hv, Ok]
  · exact .zeroRow
  · next h e => exact .row h e

theorem list (g : Fine m last st s) (hs : isSet st r.toNat = true) (h : m.reg s.func r.toNat = some (.list t)) :
    Ok m last (s.list r) fun xs => Has m s.rows (.list xs) (.list t) := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; next h => simpa only [State.list, hv, Ok] using .list h

theorem map (g : Fine m last st s) (hs : isSet st r.toNat = true) (h : m.reg s.func r.toNat = some (.map k v)) :
    Ok m last (s.map r) fun xs => Has m s.rows (.map xs) (.map k v) := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; next hk hv' => simpa only [State.map, hv, Ok] using .map hk hv'

theorem key (g : Fine m last st s) (hs : isSet st r.toNat = true) (h : m.reg s.func r.toNat = some type)
    (hk : type.isKey = true) : Ok m last (s.key r) fun k => Has m s.rows k.value type := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht <;> simp [Ty.isKey] at hk <;> simp [State.key, hv, Ok, Value.key?, Key.value] <;> constructor

theorem pair (g : Fine m last st s) (sb : isSet st b.toNat = true) (sc : isSet st c.toNat = true)
    (hb : m.reg s.func b.toNat = some .int ∨ m.reg s.func b.toNat = some .bool)
    (hc : m.reg s.func b.toNat = m.reg s.func c.toNat) : Ok m last (s.pair b c) fun _ => True := by
  rcases hb with hb | hb <;>
  · obtain ⟨v, hv, ht⟩ := g.regs.get sb hb
    obtain ⟨w, hw, hu⟩ := g.regs.get sc (hc ▸ hb)
    cases ht; cases hu; simp [State.pair, hv, hw, Ok]

end Fine

theorem span_each (h : m.checkSpan f b types count = true) (j : Nat) (hj : j < count) :
    ∃ type, m.reg f (b + j) = some type ∧ types[j]?.bind m.ty = some type := by
  have h := all_true h j hj
  simp only [Bool.and_eq_true, beq_iff_eq] at h
  obtain ⟨type, ht⟩ := Option.isSome_iff_exists.mp h.1
  exact ⟨type, ht, h.2 ▸ ht⟩

theorem reg_lt (h : m.reg f r = some type) : r < f.regs.size := by
  obtain ⟨t, ht, _⟩ := reg_some h
  exact (Array.getElem?_eq_some_iff.mp ht).1

namespace Fine

theorem span (g : Fine m last st s) (h : m.checkSpan s.func b types count = true)
    (hs : ∀ j, j < count → isSet st (b + j) = true) :
    Ok m last (s.span b count) fun xs => xs.size = count ∧ ∀ (j : Nat) v, xs[j]? = some v →
      ∃ type, types[j]?.bind m.ty = some type ∧ Has m s.rows v type := by
  have size : (s.regs.extract b (b + count)).size = count := by
    rw [Array.size_extract]
    cases count with
    | zero => omega
    | succ n =>
      obtain ⟨_, ht, _⟩ := span_each h n (Nat.lt_succ_self n)
      have := g.regs.1 ▸ reg_lt ht
      omega
  have each : ∀ (j : Nat) v, (s.regs.extract b (b + count))[j]? = some v →
      ∃ type, types[j]?.bind m.ty = some type ∧ Has m s.rows v type := by
    intro j v hv
    have hj : j < count := size ▸ (Array.getElem?_eq_some_iff.mp hv).1
    obtain ⟨type, ht, hty⟩ := span_each h j hj
    obtain ⟨w, hw, h⟩ := g.regs.get (hs j hj) ht
    rw [Array.getElem?_extract] at hv
    split at hv
    · rw [hw] at hv; cases hv; exact ⟨type, hty, h⟩
    · cases hv
  have there : (s.regs.extract b (b + count)).all Value.isThere = true := by
    rw [Array.all_eq_true]
    intro j hj
    obtain ⟨_, _, h⟩ := each j _ (Array.getElem?_eq_getElem hj)
    exact h.isThere
  unfold State.span
  dsimp only
  rw [ite_eq_left ⟨size, there⟩]
  exact ⟨size, each⟩

/-! ## Going on -/

theorem steps (g : Fine m last st s) (n : Nat) : Fine m last st { s with steps := n } :=
  ⟨g.func, g.regs, g.stack, g.rows⟩

/-- Goes on at a place where the check knows no more than what is true. -/
theorem goOn (g : Fine m last st s) (hk : fits (m.known s.func) s.pc st = true) : Good m last s := by
  obtain ⟨old, hk, hr⟩ := fits_regs hk g.regs
  exact ⟨old, hk, g.func, hr, g.stack, g.rows⟩

theorem next (g : Fine m last st s) (hk : fits (m.known s.func) (s.pc + 1) st = true) :
    Ok m last s.next (Good m last) :=
  goOn (s := { s with pc := s.pc + 1 }) ⟨g.func, g.regs, g.stack, g.rows⟩ hk

theorem jump (g : Fine m last st s) (hk : fits (m.known s.func) i.at st = true) :
    Ok m last (s.jump i) (Good m last) :=
  goOn (s := { s with pc := i.at }) ⟨g.func, g.regs, g.stack, g.rows⟩ hk

/-- What `State.put` leaves. -/
theorem putThen {a : UInt8} (g : Fine m last st s) (h : m.reg s.func a.toNat = some type) :
    Ok m last (s.put a v) (· = { s with regs := s.regs.setIfInBounds a.toNat v, pc := s.pc + 1 }) := by
  simp only [State.put, g.regs.1 ▸ reg_lt h, ite_true, Ok]

theorem set {a : UInt8} (g : Fine m last st s) (h : m.reg s.func a.toNat = some type) (hv : Has m s.rows v type) (pc : Nat) :
    Fine m last (setState st a.toNat new) { s with regs := s.regs.setIfInBounds a.toNat v, pc } :=
  ⟨g.func, g.regs.set (.inr fun type' h' => by rw [h] at h'; cases h'; exact hv), g.stack, g.rows⟩

theorem update {a : UInt8} (g : Fine m last st s) (h : m.reg s.func a.toNat = some type) (hv : Has m s.rows v type) (pc : Nat) :
    Fine m last st { s with regs := s.regs.setIfInBounds a.toNat v, pc } :=
  ⟨g.func, g.regs.update fun type' h' => by rw [h] at h'; cases h'; exact hv, g.stack, g.rows⟩

theorem clear (g : Fine m last st s) (a : UInt8) : Fine m last (setState st a.toNat .unset) (s.clear a) :=
  ⟨g.func, g.regs.set (.inl rfl), g.stack, g.rows⟩

/-- `put` as the last thing that an instruction does. -/
theorem put {a : UInt8} (g : Fine m last st s) (hk : fits (m.known s.func) (s.pc + 1) (setState st a.toNat new) = true)
    (h : m.reg s.func a.toNat = some type) (hv : Has m s.rows v type) : Ok m last (s.put a v) (Good m last) := by
  simp only [State.put, g.regs.1 ▸ reg_lt h, ite_true, Ok]
  exact (g.set h hv _).goOn hk

theorem leave (g : Fine m last st s) (h : Results m s.rows s.func.results results) :
    Ok m last (s.leave results) (Good m last) := by
  have hs := g.stack
  unfold State.leave
  split
  · next e =>
    rw [e] at hs
    exact (show s.func.results = last from hs) ▸ h
  · next w rest e =>
    rw [e] at hs
    obtain ⟨hf, ha, hspan, ⟨st, hk, hr⟩, hrest⟩ := hs
    refine goOn (st := callState st w.regs.size s.func.results.size) ⟨hf, ⟨?_, fun j type v hj ht hv => ?_⟩, hrest, g.rows⟩ hk
    · have : w.regs.size + results.size ≤ w.func.regs.size := by
        rw [h.1]
        cases hc : s.func.results.size with
        | zero => omega
        | succ n =>
          obtain ⟨_, ht, _⟩ := span_each hspan n (by omega)
          have := reg_lt ht
          omega
      simp only [fill, Array.size_append, Array.size_replicate]
      omega
    · dsimp only at ht hv
      by_cases h1 : j < w.regs.size
      · refine hr j type v (callState_kept h1 hj) ht ?_
        rw [← hv]
        simp [fill, Array.getElem?_append, h1]
      · by_cases h2 : j < w.regs.size + results.size
        · simp only [fill, Array.getElem?_append, Array.size_append, h1, h2, ite_true, ite_false] at hv
          obtain ⟨type', hty, hv'⟩ := h.2 _ _ hv
          obtain ⟨type'', ht', hty'⟩ := span_each hspan (j - w.regs.size) (by have := h.1; omega)
          rw [show w.regs.size + (j - w.regs.size) = j by omega, ht] at ht'
          rw [hty] at hty'; cases ht'; cases hty'; exact hv'
        · exact absurd (callState_after (by have := h.1; omega)) hj

end Fine

theorem clear_put {a : UInt8} : (s.clear a).put a v = s.put a v := by
  simp [State.clear, State.put]

/-! ## What the check says -/

theorem types_good (hm : m.check = true) {t : UInt16} (h : m.ty t = some type) :
    m.checkType t.toNat type = true := by
  simp only [Module.check, Bool.and_eq_true] at hm
  obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
  exact e ▸ all_true hm.1.1 _ hlt

theorem func_good (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) : m.checkFunc f = true := by
  simp only [Module.check, Bool.and_eq_true, Array.all_eq_true] at hm
  obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
  exact e ▸ hm.2 k hlt

theorem func_regs (h : m.checkFunc f = true) : f.regs.size ≤ 256 ∧ f.inputs.toNat ≤ f.regs.size := by
  simp only [Module.checkFunc, Module.checkShape, Bool.and_eq_true, decide_eq_true_eq] at h
  exact ⟨h.1.1.1.1.1.1.1.1.1, h.1.1.1.1.1.2⟩

theorem func_entry (h : m.checkFunc f = true) : fits (m.known f) 0 f.entry = true := by
  simp only [Module.checkFunc, Module.checkKnown, Bool.and_eq_true] at h
  exact h.2.1.2

/-- These ways are there, and what is known fits each of them. -/
def Leads (known : Known) (ways : Option (List (Nat × States))) : Prop :=
  ∃ list, ways = some list ∧ ∀ way ∈ list, fits known way.1 way.2 = true

theorem leads_none : Leads known none ↔ False := by simp [Leads]

theorem leads_if [Decidable c] : Leads known (if c then x else none) ↔ c ∧ Leads known x := by
  by_cases h : c <;> simp [h, leads_none]

theorem leads_nil : Leads known (some []) ↔ True := by simp [Leads]

theorem leads_one : Leads known (some [(k, new)]) ↔ fits known k new = true := by simp [Leads]

theorem leads_two : Leads known (some [(k, new), (k', new')]) ↔ fits known k new = true ∧ fits known k' new' = true :=
  ⟨fun ⟨_, e, h⟩ => by cases e; exact ⟨h _ (.head _), h _ (.tail _ (.head _))⟩, fun ⟨h, h'⟩ => ⟨_, rfl, fun way hw => by
    rcases List.mem_cons.mp hw with e | hw
    · exact e ▸ h
    · exact List.mem_singleton.mp hw ▸ h'⟩⟩

/-- What is true of an instruction that the check knows the states of. -/
theorem func_ins (h : m.checkFunc f = true) (hk : (m.known f)[pc]? = some (some st)) :
    ∃ i, f.code[pc]? = some i ∧ m.checkIns f pc i = true ∧ Leads (m.known f) (m.ways f pc i st) := by
  simp only [Module.checkFunc, Module.checkKnown, Bool.and_eq_true, beq_iff_eq] at h
  obtain ⟨⟨_, hi⟩, ⟨hsize, _⟩, hw⟩ := h
  have hlt : pc < f.code.size := hsize ▸ (Array.getElem?_eq_some_iff.mp hk).1
  refine ⟨f.code[pc], Array.getElem?_eq_getElem hlt, all_true hi pc hlt, ?_⟩
  have hw := all_true hw pc hlt
  simp only [Array.getD_eq_getD_getElem?, hk, Option.getD_some] at hw
  split at hw
  · next ways e => exact ⟨ways, e, List.all_eq_true.mp hw⟩
  · cases hw

theorem key_type (hm : m.check = true) {t : UInt16} (h : m.ty t = some (.map k v)) (hk : m.ty k = some type) :
    type.isKey = true := by
  have := types_good hm h
  simp only [Module.checkType, Bool.and_eq_true, hk, Option.any_some] at this
  exact this.2

theorem is_some {r : UInt8} (h : m.is f r t = true) : ∃ type, t = some type ∧ m.reg f r.toNat = some type := by
  simp only [Module.is, Bool.and_eq_true, beq_iff_eq] at h
  obtain ⟨type, ht⟩ := Option.isSome_iff_exists.mp h.1
  exact ⟨type, ht, h.2.trans ht⟩

theorem item_some (h : m.itemOf t = some type) : ∃ item, t = some (.list item) ∧ m.ty item = some type := by
  unfold Module.itemOf at h
  split at h
  · exact ⟨_, rfl, h⟩
  · cases h

theorem record_some (h : m.recordOf t = some (r, types)) : t = some (.record r) ∧ m.records[r.toNat]? = some types := by
  unfold Module.recordOf at h
  split at h
  · simp only [Option.map_eq_some_iff, Prod.mk.injEq] at h
    obtain ⟨_, hr, e, e'⟩ := h
    subst e; subst e'; exact ⟨rfl, hr⟩
  · cases h

theorem field_some (h : m.fieldOf t k = some type) :
    ∃ r types u, m.recordOf t = some (r, types) ∧ types[k]? = some u ∧ m.ty u = some type := by
  simp only [Module.fieldOf, Option.bind_eq_some_iff] at h
  obtain ⟨⟨r, types⟩, hr, u, hu, hty⟩ := h
  exact ⟨r, types, u, hr, hu, hty⟩

theorem zero_has {t : UInt16} (h : m.ty t = some type) : Has m rows (m.zero t) type := by
  simp only [Module.zero, h, Option.map_some, Option.getD_some]
  cases type <;> simp only [Ty.zero] <;> constructor <;> simp

theorem Fields.set (h : Fields m rows types values)
    (hv : ∀ t type, types[r]? = some t → m.ty t = some type → Has m rows v type) :
    Fields m rows types (values.setIfInBounds r v) := by
  refine ⟨by simpa using h.1, fun j t type w ht hty hw => ?_⟩
  rw [Array.getElem?_setIfInBounds] at hw
  split at hw
  · next e =>
    subst e
    split at hw
    · cases hw; exact hv t type ht hty
    · cases hw
  · exact h.2 j t type w ht hty hw

/-! ## One step -/

theorem inside_lt {n : Int64} {size k : Nat} (h : inside n size = some k) : k < size := by
  unfold inside at h
  split at h
  · next hn => cases h; exact hn.2
  · cases h

theorem getD_mem {xs : Array α} {k : Nat} (h : k < xs.size) : xs.getD k d ∈ xs := by
  simp [Array.getD, h]

theorem mem_set {xs : Array α} {k : Nat} (h : x ∈ xs.setIfInBounds k v) : x ∈ xs ∨ x = v := by
  obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp h
  rw [Array.getElem?_setIfInBounds] at hj
  split at hj
  · split at hj
    · cases hj; exact .inr rfl
    · cases hj
  · exact .inl (Array.mem_of_getElem? hj)

theorem mem_erase {xs : Array α} {k : Nat} (h : x ∈ xs.eraseIdxIfInBounds k) : x ∈ xs := by
  unfold Array.eraseIdxIfInBounds at h
  split at h
  · exact Array.mem_of_mem_eraseIdx h
  · exact h

theorem GrowsPush {row : Row} : Grows rows (rows.push row) := by
  intro n old h
  obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
  exact ⟨old, by rw [Array.getElem?_push_lt hlt, e], rfl⟩

theorem mem_insert {xs : Array α} {k : Nat} (h : x ∈ xs.insertIdxIfInBounds k v) : x ∈ xs ∨ x = v := by
  unfold Array.insertIdxIfInBounds at h
  split at h
  · rcases Array.mem_insertIdx.mp h with h | h
    · exact .inr h
    · exact .inl h
  · exact .inl h

/-- What `New` does to the rows. -/
theorem Fine.push (g : Fine m last st s) {r : UInt16} {types : Array UInt16} (hr : m.records[r.toNat]? = some types)
    (hf : Fields m s.rows types fields) :
    Fine m last st { s with rows := s.rows.push { record := r, fields } } := by
  refine ⟨g.func, g.regs.grow GrowsPush, g.stack.grow GrowsPush, fun n row h => ?_⟩
  dsimp only at h
  rw [Array.getElem?_push] at h
  split at h
  · cases h; exact ⟨types, hr, hf.grow GrowsPush⟩
  · obtain ⟨types', hr', hf'⟩ := g.rows n row h
    exact ⟨types', hr', hf'.grow GrowsPush⟩

/-- What `SetF` does to the rows. -/
theorem Fine.setField (g : Fine m last st s) {r : UInt16} {n k : Nat}
    (hrow : ∃ row, s.rows[n]? = some row ∧ row.record = r)
    (hv : ∀ types t type, m.records[r.toNat]? = some types → types[k]? = some t → m.ty t = some type →
      Has m s.rows v type) :
    Fine m last st { s with rows := s.rows.modify n fun row => { row with fields := row.fields.setIfInBounds k v } } := by
  have grows : Grows s.rows (s.rows.modify n fun row => { row with fields := row.fields.setIfInBounds k v }) := by
    intro j row h
    by_cases e : n = j
    · exact ⟨{ row with fields := row.fields.setIfInBounds k v }, by simp [Array.getElem?_modify, e, h], rfl⟩
    · exact ⟨row, by simp [Array.getElem?_modify, e, h], rfl⟩
  refine ⟨g.func, g.regs.grow grows, g.stack.grow grows, fun j row h => ?_⟩
  dsimp only at h
  rw [Array.getElem?_modify] at h
  split at h
  · next e =>
    subst e
    obtain ⟨old, hold, hrec⟩ := hrow
    simp only [hold, Option.map_some, Option.some.injEq] at h
    subst h
    obtain ⟨types, hr, hf⟩ := g.rows _ _ hold
    exact ⟨types, hr, (hf.set fun t type ht hty => hv types t type (hrec ▸ hr) ht hty).grow grows⟩
  · obtain ⟨types, hr, hf⟩ := g.rows j row h
    exact ⟨types, hr, hf.grow grows⟩

/-- A field of a record, also of the zero row. -/
theorem Fine.field (g : Fine m last st s) {r : UInt16} {types : Array UInt16} {t : UInt16}
    (hr : m.records[r.toNat]? = some types) (ht : types[k]? = some t) (hty : m.ty t = some type)
    (hx : Has m s.rows x (.record r)) : Ok m last (m.field s types k x) fun v => Has m s.rows v type := by
  cases hx with
  | zeroRow =>
    refine (Ok.need ht).bind fun _ e => ?_
    subst e
    exact zero_has hty
  | @row n row _ hn hrec =>
    obtain ⟨types', hr', hf⟩ := g.rows n row hn
    rw [hrec, hr] at hr'; cases hr'
    have hlt := hf.1 ▸ (Array.getElem?_eq_some_iff.mp ht).1
    have hv := Array.getElem?_eq_getElem hlt
    simp only [Module.field, hn, Option.bind_some, hv]
    exact hf.2 _ t type _ ht hty hv

theorem list_mem (h : Has m rows (.list xs) (.list t)) (hty : m.ty t = some type) : ∀ x ∈ xs, Has m rows x type := by
  cases h; next h => exact h type hty

theorem map_key (h : Has m rows (.map xs) (.map k v)) (hty : m.ty k = some type) :
    ∀ x ∈ xs, Has m rows x.1.value type := by
  cases h; next h _ => exact h type hty

theorem map_value (h : Has m rows (.map xs) (.map k v)) (hty : m.ty v = some type) :
    ∀ x ∈ xs, Has m rows x.2 type := by
  cases h; next h => exact h type hty

/-- A list whose items all come from good places. -/
theorem list_has (h : ∀ type, m.ty t = some type → ∀ x ∈ xs, Has m rows x type) : Has m rows (.list xs) (.list t) :=
  .list h

/-- The texts in a list of them -/
theorem texts_good (h : ∀ x ∈ xs, Has m rows x .text) : Ok m last (textsIn xs) fun _ => True :=
  Ok.each fun x hx => by cases h x (Array.mem_toList_iff.mp hx); trivial

/-- One step from a good state is a good state or a good end. -/
theorem step_good (hm : m.check = true) (g : Good m last s) : Ok m last (m.step s) (Good m last) := by
  obtain ⟨st, hknown, g⟩ := g
  obtain ⟨i, hi, hc, hw⟩ := func_ins g.func hknown
  clear hknown
  unfold Module.step
  simp only [hi]
  unfold Module.checkIns at hc
  unfold Module.ways at hw
  cases hop : i.op <;> simp only [hop] at hc hw ⊢ <;>
    try simp only [Bool.and_eq_true, Bool.or_eq_true, beq_iff_eq, bne_iff_ne, decide_eq_true_eq, leads_if, leads_nil, leads_one,
      leads_two] at hc hw
  case Int => exact g.put hw hc .int
  case IntK => exact (Ok.need (Array.getElem?_eq_getElem hc.2)).bind fun _ _ => g.put hw hc.1.1 .int
  case Num => exact (Ok.need (Array.getElem?_eq_getElem hc.2)).bind fun _ _ => g.put hw hc.1.1 .num
  case Bool => exact g.put hw hc.1 .bool
  case Text => exact (Ok.need (Array.getElem?_eq_getElem hc.2)).bind fun _ _ => g.put hw hc.1.1 .text
  case Move =>
    obtain ⟨type, hb, ha⟩ := is_some hc
    exact (g.get hw.1 hb).bind fun _ hv => g.put hw.2 ha hv
  case Lend =>
    obtain ⟨type, hb, ha⟩ := is_some hc.1
    exact (g.get hw.1.1 hb).bind fun _ hv => g.put hw.2 ha hv
  case Take =>
    obtain ⟨type, hb, ha⟩ := is_some hc
    exact (g.get (owned_set hw.1.2) hb).bind fun _ hv => (g.clear i.b).put hw.2 ha hv
  case AddI | SubI | MulI =>
    exact (g.int hw.1.1 hc.1.2).bind fun _ _ => (g.int hw.1.2 hc.2).bind fun _ _ => Ok.whole.bind fun _ _ =>
      g.put hw.2 hc.1.1 .int
  case DivI | RemI =>
    refine (g.int hw.1.1 hc.1.2).bind fun _ _ => (g.int hw.1.2 hc.2).bind fun _ _ => ?_
    split
    · trivial
    · exact Ok.whole.bind fun _ _ => g.put hw.2 hc.1.1 .int
  case AddIK | MulIK => exact (g.int hw.1 hc.2).bind fun _ _ => Ok.whole.bind fun _ _ => g.put hw.2 hc.1 .int
  case RemIK => exact (g.int hw.1 hc.1.2).bind fun _ _ => Ok.whole.bind fun _ _ => g.put hw.2 hc.1.1 .int
  case AddN | SubN | MulN | DivN | RemN =>
    exact (g.num hw.1.1 hc.1.2).bind fun _ _ => (g.num hw.1.2 hc.2).bind fun _ _ => g.put hw.2 hc.1.1 .num
  case ToNum => exact (g.int hw.1 hc.2).bind fun _ _ => g.put hw.2 hc.1 .num
  case Floor => exact (g.num hw.1 hc.2).bind fun _ _ => Ok.floor.bind fun _ _ => g.put hw.2 hc.1 .int
  case ScaleN =>
    exact (g.int hw.1.1 hc.1.2).bind fun _ _ => (g.num hw.1.2 hc.2).bind fun _ _ => g.put hw.2 hc.1.1 .num
  case MulAddN =>
    exact (g.num hw.1.1.1 hc.1.1).bind fun _ _ => (g.num hw.1.1.2 hc.1.2).bind fun _ _ =>
      (g.num hw.1.2 hc.2).bind fun _ _ => g.put hw.2 hc.1.1 .num
  case EqI => exact (g.pair hw.1.1 hw.1.2 hc.1.2 hc.2).bind fun _ _ => g.put hw.2 hc.1.1 .bool
  case LtI | LeI =>
    exact (g.int hw.1.1 hc.1.2).bind fun _ _ => (g.int hw.1.2 hc.2).bind fun _ _ => g.put hw.2 hc.1.1 .bool
  case EqN | LtN | LeN =>
    exact (g.num hw.1.1 hc.1.2).bind fun _ _ => (g.num hw.1.2 hc.2).bind fun _ _ => g.put hw.2 hc.1.1 .bool
  case EqT =>
    exact (g.text hw.1.1 hc.1.2).bind fun _ _ => (g.text hw.1.2 hc.2).bind fun _ _ => g.put hw.2 hc.1.1 .bool
  case LtT =>
    exact (g.text hw.1.1 hc.1.2).bind fun _ _ => (g.text hw.1.2 hc.2).bind fun _ _ =>
      Ok.useSteps fun n => (g.steps n).put hw.2 hc.1.1 .bool
  case EqR =>
    obtain ⟨⟨ha, hb⟩, hbc⟩ := hc
    split at hb
    · next hb' =>
      exact (g.record hw.1.1 hb').bind fun _ _ => (g.record hw.1.2 (hbc ▸ hb')).bind fun _ _ => g.put hw.2 ha .bool
    · cases hb
  case Not => exact (g.bool hw.1 hc.2).bind fun _ _ => g.put hw.2 hc.1 .bool
  case Jump => exact g.jump hw
  case Back => exact Ok.useSteps fun n => (g.steps n).jump hw
  case JumpIf =>
    refine (g.bool hw.1 hc.1).bind fun _ _ => ?_
    split
    · exact g.jump hw.2.2
    · exact g.next hw.2.1
  case JumpNot =>
    refine (g.bool hw.1 hc.1).bind fun _ _ => ?_
    split
    · exact g.next hw.2.1
    · exact g.jump hw.2.2
  case JumpLtI | JumpLeI =>
    refine (g.int hw.1.1 hc.1.1).bind fun _ _ => (g.int hw.1.2 hc.1.2).bind fun _ _ => ?_
    split
    · exact g.jump hw.2.2
    · exact g.next hw.2.1
  case JumpLtIK =>
    refine (g.int hw.1 hc.1).bind fun _ _ => ?_
    split
    · exact g.jump hw.2.2
    · exact g.next hw.2.1
  case Loop =>
    refine Ok.useSteps fun n => ?_
    have g := g.steps n
    refine (g.int hw.1.1 hc.1.1).bind fun _ _ => Ok.whole.bind fun n _ => (g.putThen hc.1.1).bind fun _ e => ?_
    subst e
    have g := g.update hc.1.1 (.int (n := n)) (s.pc + 1)
    refine (g.int hw.1.2 hc.1.2).bind fun _ _ => ?_
    split
    · exact g.jump hw.2.2
    · exact g.goOn hw.2.1
  case Some =>
    split at hc
    · next t ha =>
      obtain ⟨type, ht, hb⟩ := is_some hc
      refine (g.get hw.1 hb).bind fun v hv => g.put hw.2 ha (.some fun type' ht' => ?_)
      rw [ht] at ht'; cases ht'; exact hv
    · cases hc
  case Nil =>
    split at hc
    · next ha => exact g.put hw ha .nil
    · cases hc
  case JumpNil =>
    split at hc
    · next t hb =>
      simp only [Bool.and_eq_true] at hc
      obtain ⟨type, ht, ha⟩ := is_some hc.1
      refine (g.get hw.1 hb).bind fun v hv => ?_
      cases hv with
      | nil => exact g.jump hw.2.2
      | some h => exact g.put hw.2.1 ha (h type ht)
    · cases hc
  case Call =>
    obtain ⟨_, hc⟩ := hc
    split at hc
    · next f hf =>
      simp only [hf, leads_if, leads_one] at hw
      simp only [Bool.and_eq_true] at hc
      obtain ⟨⟨ha, hres⟩, hspan⟩ := hc
      obtain ⟨type, ha⟩ := Option.isSome_iff_exists.mp ha
      refine Ok.useSteps fun n => ?_
      split
      · trivial
      · refine (Ok.need hf).bind fun f e => ?_
        subst e
        refine ((g.steps n).span hspan fun j hj => ?_).bind fun xs ⟨hsize, hxs⟩ => ?_
        · have := all_true hw.1 j hj
          rw [isSet_iff]
          intro e
          simp [e, mayGive] at this
        have hgood := func_good hm hf
        have hregs := func_regs hgood
        have hlt := g.regs.1 ▸ reg_lt ha
        have hkept : (s.regs.extract 0 i.a.toNat).size = i.a.toNat := by rw [Array.size_extract]; omega
        refine Fine.goOn (st := f.entry) ⟨hgood, ⟨?_, fun j type v hj ht hv => ?_⟩, ⟨g.func, ?_, ?_, ⟨st, ?_, ?_⟩, g.stack⟩,
          g.rows⟩ (func_entry hgood)
        · simp only [fill, Array.size_append, Array.size_replicate]; omega
        · dsimp only at ht hv
          by_cases h1 : j < f.inputs.toNat
          · simp only [fill, Array.getElem?_append, hsize, h1, ite_true] at hv
            obtain ⟨type', hty, h⟩ := hxs j v hv
            rw [show m.reg f j = f.regs[j]?.bind m.ty from rfl, hty] at ht
            cases ht; exact h
          · exact absurd (by
              simp only [stateOf, Func.entry, Array.getD_eq_getD_getElem?, Array.getElem?_mapIdx]
              cases f.regs[j]? <;> simp [h1]) hj
        · rw [hkept]; exact reg_lt ha
        · rw [hkept]; exact hres
        · rw [hkept]; exact hw.2
        · intro j type v hj ht hv
          rw [Array.getElem?_extract] at hv
          split at hv
          · rw [Nat.zero_add] at hv; exact g.regs.2 j type v hj ht hv
          · cases hv
    · cases hc
  case Ret =>
    exact (g.span hc fun j hj => owned_set (all_true hw.1 j hj)).bind fun _ h => g.leave h
  case Stop => trivial
  case New =>
    split at hc
    · next r types hr =>
      simp only [hr, leads_if, leads_one] at hw
      obtain ⟨ha, hrec⟩ := record_some hr
      refine (Ok.need hr).bind fun _ e => ?_
      subst e
      refine (g.span hc (all_true hw.1)).bind fun xs ⟨hsize, hxs⟩ => ?_
      have g := g.push hrec (fields := xs) ⟨hsize.symm, fun j t type v ht hty hv => by
        obtain ⟨type', hty', h⟩ := hxs j v hv
        simp only [ht, Option.bind_some, hty, Option.some.injEq] at hty'
        exact hty' ▸ h⟩
      refine g.put hw.2 ha ?_
      simp only [Array.size_push]
      exact .row (row := { record := r, fields := xs }) (by simp) rfl
    · cases hc
  case NoRow =>
    split at hc
    · next ha => exact g.put hw ha .zeroRow
    · cases hc
  case GetF =>
    obtain ⟨type, hfield, ha⟩ := is_some hc.2
    obtain ⟨r, types, t, hr, ht, hty⟩ := field_some hfield
    obtain ⟨hb, hrec⟩ := record_some hr
    refine (Ok.need hr).bind fun _ e => ?_
    subst e
    exact (g.get hw.1 hb).bind fun x hx => (g.field hrec ht hty hx).bind fun v hv => g.put hw.2 ha hv
  case SetF =>
    obtain ⟨type, hfield, hb⟩ := is_some hc.2
    obtain ⟨r, types, t, hr, ht, hty⟩ := field_some hfield
    obtain ⟨ha, hrec⟩ := record_some hr
    refine (g.get hw.1.2 hb).bind fun v hv => (g.record hw.1.1 ha).bind fun row hrow => ?_
    cases hrow with
    | zeroRow => trivial
    | @row n row _ hn hr' =>
      simp only [(Array.getElem?_eq_some_iff.mp hn).1, ite_true]
      refine (g.setField ⟨row, hn, hr'⟩ fun types' t' type' hrec' ht' hty' => ?_).next hw.2
      rw [hrec] at hrec'; cases hrec'
      rw [ht] at ht'; cases ht'
      rw [hty] at hty'; cases hty'
      exact hv
  case NewL =>
    split at hc
    · next ha => exact g.put hw ha (.list (by simp))
    · cases hc
  case LenL =>
    obtain ⟨ha, hb⟩ := hc
    split at hb
    · rename m.reg _ _ = some (.list _) => h
      exact (g.list hw.1 h).bind fun _ _ => Ok.whole.bind fun _ _ => g.put hw.2 ha .int
    · cases hb
  case GetL =>
    obtain ⟨type, hitem, ha⟩ := is_some hc.1
    obtain ⟨t, hb, hty⟩ := item_some hitem
    refine (g.list hw.1.1 hb).bind fun xs hxs => (g.int hw.1.2 hc.2).bind fun _ _ => ?_
    split
    · next hn => exact g.put hw.2 ha (list_mem hxs hty _ (getD_mem (inside_lt hn)))
    · trivial
  case TryL =>
    obtain ⟨type, hitem, ha⟩ := is_some hc.1.1
    obtain ⟨t, hb, hty⟩ := item_some hitem
    refine (g.list hw.1.1 hb).bind fun xs hxs => (g.int hw.1.2 hc.1.2).bind fun _ _ => ?_
    split
    · next hn => exact g.put hw.2.1 ha (list_mem hxs hty _ (getD_mem (inside_lt hn)))
    · exact g.jump hw.2.2
  case GetLF =>
    obtain ⟨type, hfield, ha⟩ := is_some hc.1.2
    obtain ⟨r, types, t, hr, ht, hty⟩ := field_some hfield
    obtain ⟨hitem, hrec⟩ := record_some hr
    obtain ⟨u, hb, hu⟩ := item_some hitem
    refine (Ok.need hr).bind fun _ e => ?_
    subst e
    refine (g.list hw.1.1 hb).bind fun xs hxs => (g.int hw.1.2 hc.2).bind fun _ _ => ?_
    split
    · next hn =>
      exact (g.field hrec ht hty (list_mem hxs hu _ (getD_mem (inside_lt hn)))).bind fun v hv => g.put hw.2 ha hv
    · trivial
  case Each =>
    obtain ⟨type, hitem, ha⟩ := is_some hc.1.1
    obtain ⟨t, hb, hty⟩ := item_some hitem
    refine Ok.useSteps fun n => ?_
    have g := g.steps n
    refine (g.list hw.1.1 hb).bind fun xs hxs => (g.int hw.1.2 hc.1.2).bind fun _ _ => Ok.whole.bind fun n _ =>
      (g.putThen hc.1.2).bind fun _ e => ?_
    subst e
    have g := g.update hc.1.2 (.int (n := n)) (s.pc + 1)
    split
    · next hn =>
      refine (g.putThen ha).bind fun _ e => ?_
      subst e
      exact (g.set ha (list_mem hxs hty _ (getD_mem (inside_lt hn))) _).goOn hw.2.2
    · exact g.goOn hw.2.1
  case SumF =>
    obtain ⟨type, hfield, ha⟩ := is_some hc.1.2
    obtain ⟨r, types, t, hr, ht, hty⟩ := field_some hfield
    obtain ⟨hitem, hrec⟩ := record_some hr
    obtain ⟨u, hb, hu⟩ := item_some hitem
    refine (Ok.need hr).bind fun _ e => ?_
    subst e
    refine (g.list hw.1 hb).bind fun xs hxs => Ok.useSteps fun n => ?_
    have g := g.steps n
    have each : ∀ x ∈ xs.toList, Ok m last (m.field { s with steps := n } types i.at x) fun v => Has m s.rows v type :=
      fun x hx => g.field hrec ht hty (list_mem hxs hu _ (Array.mem_toList_iff.mp hx))
    rcases hc.2 with ha' | ha' <;> rw [ha'] at ha <;> cases ha <;> simp only [ha']
    · refine (Ok.fold fun x hx _ => (each x hx).bind fun v hv => ?_).bind fun _ _ => g.put hw.2 ha' .int
      cases hv; exact Ok.whole
    · refine (Ok.fold fun x hx _ => (each x hx).bind fun v hv => ?_).bind fun _ _ => g.put hw.2 ha' .num
      cases hv; trivial
  case SetL | Insert =>
    obtain ⟨type, hitem, hv⟩ := is_some hc.1
    obtain ⟨t, ha, hty⟩ := item_some hitem
    refine (g.int hw.1.1.1 hc.2).bind fun _ _ => (g.get hw.1.1.2 hv).bind fun v hv' =>
      (g.list (owned_set hw.1.2) ha).bind fun xs hxs => ?_
    have new : ∀ ys : Array Value, (∀ x ∈ ys, x ∈ xs ∨ x = v) → Has m s.rows (.list ys) (.list t) := by
      refine fun ys h => .list fun type' hty' x hx => ?_
      rcases h x hx with h | h
      · exact list_mem hxs hty' x h
      · rw [hty] at hty'; cases hty'; exact h ▸ hv'
    first
    | split
      · rw [clear_put]; exact g.put hw.2 ha (new _ fun x hx => mem_set hx)
      · trivial
    | refine Ok.useSteps fun n => ?_
      split
      · rw [clear_put]; exact (g.steps n).put hw.2 ha (new _ fun x hx => mem_insert hx)
      · trivial
  case Push =>
    obtain ⟨type, hitem, hv⟩ := is_some hc
    obtain ⟨t, ha, hty⟩ := item_some hitem
    refine (g.get hw.1.1 hv).bind fun v hv' => (g.list (owned_set hw.1.2) ha).bind fun xs hxs => ?_
    rw [clear_put]
    refine g.put hw.2 ha (.list fun type' hty' x hx => ?_)
    rcases Array.mem_push.mp hx with h | h
    · exact list_mem hxs hty' x h
    · rw [hty] at hty'; cases hty'; exact h ▸ hv'
  case Append =>
    obtain ⟨ha, hb⟩ := hc
    split at ha
    · rename m.reg _ _ = some (.list _) => h
      refine (g.list hw.1.1.1.1 (hb ▸ h)).bind fun ys hys => (g.list (owned_set hw.1.2) h).bind fun xs hxs =>
        Ok.useSteps fun n => ?_
      rw [clear_put]
      refine (g.steps n).put hw.2 h (.list fun type hty x hx => ?_)
      rcases Array.mem_append.mp hx with h' | h'
      · exact list_mem hxs hty x h'
      · exact list_mem hys hty x h'
    · cases ha
  case RemoveL =>
    obtain ⟨ha, hb⟩ := hc
    split at ha
    · rename m.reg _ _ = some (.list _) => h
      refine (g.int hw.1.1 hb).bind fun _ _ => (g.list (owned_set hw.1.2) h).bind fun xs hxs => Ok.useSteps fun n => ?_
      split
      · rw [clear_put]
        exact (g.steps n).put hw.2 h (.list fun type hty x hx => list_mem hxs hty x (mem_erase hx))
      · trivial
    · cases ha
  case NewM =>
    split at hc
    · next ha => exact g.put hw ha (.map (by simp) (by simp))
    · cases hc
  case LenM =>
    obtain ⟨ha, hb⟩ := hc
    split at hb
    · rename m.reg _ _ = some (.map _ _) => h
      exact (g.map hw.1 h).bind fun _ _ => Ok.whole.bind fun _ _ => g.put hw.2 ha .int
    · cases hb
  case TryM =>
    split at hc
    · next k v hb =>
      simp only [Bool.and_eq_true] at hc
      obtain ⟨type, hv, ha⟩ := is_some hc.1.1
      obtain ⟨key, hk, hc'⟩ := is_some hc.1.2
      obtain ⟨t, _, ht⟩ := reg_some hb
      refine (g.key hw.1.2 hc' (key_type hm ht hk)).bind fun _ _ => (g.map hw.1.1 hb).bind fun xs hxs => ?_
      split
      · next hx => exact g.put hw.2.1 ha (map_value hxs hv _ (Array.mem_of_find?_eq_some hx))
      · exact g.jump hw.2.2
    · cases hc
  case SetM =>
    split at hc
    · next k v ha =>
      simp only [Bool.and_eq_true] at hc
      obtain ⟨key, hk, hb⟩ := is_some hc.1
      obtain ⟨type, hv, hc'⟩ := is_some hc.2
      obtain ⟨t, _, ht⟩ := reg_some ha
      refine (g.key hw.1.1.1 hb (key_type hm ht hk)).bind fun k' hk' => (g.get hw.1.1.2 hc').bind fun v' hv' =>
        (g.map (owned_set hw.1.2) ha).bind fun xs hxs => ?_
      have new : ∀ ys : Array (Key × Value), (∀ x ∈ ys, x ∈ xs ∨ x = (k', v')) →
          Has m s.rows (.map ys) (.map k v) := by
        refine fun ys h => .map (fun key' hty x hx => ?_) (fun type' hty x hx => ?_)
        · rcases h x hx with h | h
          · exact map_key hxs hty x h
          · rw [hk] at hty; cases hty; exact h ▸ hk'
        · rcases h x hx with h | h
          · exact map_value hxs hty x h
          · rw [hv] at hty; cases hty; exact h ▸ hv'
      split
      · rw [clear_put]; exact g.put hw.2 ha (new _ fun x hx => mem_set hx)
      · rw [clear_put]; exact g.put hw.2 ha (new _ fun x hx => Array.mem_push.mp hx)
    · cases hc
  case RemoveM =>
    split at hc
    · next k v ha =>
      obtain ⟨key, hk, hb⟩ := is_some hc
      obtain ⟨t, _, ht⟩ := reg_some ha
      refine (g.key hw.1.1 hb (key_type hm ht hk)).bind fun _ _ => (g.map (owned_set hw.1.2) ha).bind fun xs hxs =>
        Ok.useSteps fun n => ?_
      split
      · rw [clear_put]
        exact (g.steps n).put hw.2 ha (.map (fun type hty x hx => map_key hxs hty x (mem_erase hx))
          (fun type hty x hx => map_value hxs hty x (mem_erase hx)))
      · rw [clear_put]; exact (g.steps n).put hw.2 ha hxs
    · cases hc
  case KeyM =>
    split at hc
    · next k v hb =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨type, hk, ha⟩ := is_some hc.1
      refine (g.map hw.1.1 hb).bind fun xs hxs => (g.int hw.1.2 hc.2).bind fun _ _ => ?_
      split
      · next n hn =>
        refine (Ok.need (Array.getElem?_eq_getElem (inside_lt hn))).bind fun _ e => ?_
        subst e
        exact g.put hw.2 ha (map_key hxs hk _ (Array.getElem_mem _))
      · trivial
    · cases hc
  case Join =>
    exact (g.text hw.1.1 hc.1.2).bind fun _ _ => (g.text hw.1.2 hc.2).bind fun _ _ => g.put hw.2 hc.1.1 .text
  case JoinL =>
    obtain ⟨t, hb, hty⟩ := item_some hc.1.2
    exact (g.list hw.1.1 hb).bind fun xs hxs => (g.text hw.1.2 hc.2).bind fun _ _ => Ok.useSteps fun n =>
      (texts_good (list_mem hxs hty)).bind fun _ _ => (g.steps n).put hw.2 hc.1.1 .text
  case LenT => exact (g.text hw.1 hc.2).bind fun _ _ => Ok.whole.bind fun _ _ => g.put hw.2 hc.1 .int
  case IntT => exact (g.int hw.1 hc.2).bind fun _ _ => g.put hw.2 hc.1 .text
  case NumT => exact (g.num hw.1 hc.2).bind fun _ _ => g.put hw.2 hc.1 .text
  case FindT =>
    exact (g.text hw.1.1 hc.1.2).bind fun _ _ => (g.text hw.1.2 hc.2).bind fun _ _ => Ok.useSteps fun n =>
      Ok.whole.bind fun _ _ => (g.steps n).put hw.2 hc.1.1 .int
  case CutT =>
    have e : (i.c + 1).toNat = i.c.toNat + 1 := by
      have := reg_lt hc.2
      have := (func_regs g.func).1
      rw [UInt8.toNat_add]
      exact Nat.mod_eq_of_lt (by simp only [UInt8.toNat_one]; omega)
    refine (g.text hw.1.1.1 hc.1.1.2).bind fun _ _ => (g.int hw.1.1.2 hc.1.2).bind fun _ _ =>
      (g.int (e ▸ hw.1.2) (e ▸ hc.2)).bind fun _ _ => Ok.useSteps fun n => ?_
    split
    · exact (g.steps n).put hw.2 hc.1.1.1 .text
    · trivial
  case SplitT =>
    obtain ⟨t, ha, hty⟩ := item_some hc.1.1
    refine (g.text hw.1.1 hc.1.2).bind fun _ _ => (g.text hw.1.2 hc.2).bind fun _ _ => Ok.useSteps fun n =>
      (g.steps n).put hw.2 ha (.list fun type hty' x hx => ?_)
    obtain ⟨_, _, e⟩ := Array.mem_map.mp hx
    rw [hty] at hty'; cases hty'; exact e ▸ .text

/-! ## A whole run -/

/-- The state after `n` steps, if it hasn't ended. -/
def Module.after (m : Module) (s : State) : Nat → Run State
  | 0 => .ok s
  | n + 1 => m.step s >>= (m.after · n)

theorem start_good (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) (h0 : f.inputs = 0) :
    Good m f.results (m.start f steps) :=
  have hf := func_good hm h
  Fine.goOn (st := f.entry) ⟨hf, ⟨by simp [Module.start, fill], fun j type v hj _ _ => absurd (by
    simp only [stateOf, Func.entry, Array.getD_eq_getD_getElem?, Array.getElem?_mapIdx, h0]
    cases f.regs[j]? <;> simp) hj⟩, rfl, fun n row h => by simp [Module.start] at h⟩ (func_entry hf)

/-- However many steps a checked module takes, the state is good, or it ended in a good way. -/
theorem after_good (hm : m.check = true) (g : Good m last s) (n : Nat) : Ok m last (m.after s n) (Good m last) := by
  induction n generalizing s with
  | zero => exact g
  | succ n ih => exact (step_good hm g).bind fun _ g' => ih g'

/-- At each moment of a run the check knows the states of the registers, and one that it says is set holds a value of its type. -/
theorem set_holds (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) (h0 : f.inputs = 0)
    (ha : m.after (m.start f steps) n = .ok s) :
    ∃ st, (m.known s.func)[s.pc]? = some (some st) ∧ ∀ r type, isSet st r = true → m.reg s.func r = some type →
      ∃ v, s.regs[r]? = some v ∧ Has m s.rows v type := by
  have g := after_good hm (start_good (steps := steps) hm h h0) n
  rw [ha] at g
  obtain ⟨st, hk, g⟩ := g
  exact ⟨st, hk, fun r type hs ht => g.regs.get hs ht⟩

theorem run_good (hm : m.check = true) (g : Good m last s) (h : m.run s = some e) : EndGood m last e := by
  refine Module.run.partial_correctness m (fun s e => Good m last s → EndGood m last e) ?_ s e h g
  intro run ih s e h g
  have hs := step_good hm g
  split at h
  · next s' hs' => rw [hs'] at hs; exact ih s' e h hs
  · next e' hs' => rw [hs'] at hs; cases h; exact hs

/-- A function without inputs of a module that passes the check never ends in `wrong`. -/
theorem never_wrong (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) (h0 : f.inputs = 0) (steps : Nat) :
    m.run (m.start f steps) ≠ some .wrong := fun hr => run_good hm (start_good hm h h0) hr

/-- Its results are as many as it promised, and each has the type that was promised. -/
theorem results_good (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) (h0 : f.inputs = 0)
    (hr : m.run (m.start f steps) = some (.done results rows)) : Results m rows f.results results :=
  run_good hm (start_good hm h h0) hr

end Drip
