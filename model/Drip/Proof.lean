import Drip.World

/-! A module that passes the check never reaches `End.wrong`, and each register that the check says is set holds a value of its
type.

`Good` is what stays true. `step_good` says that one step keeps it, and `run_good` that the end is good as well. Nothing here
depends on how the check found the states, only on its last test that they fit (`checkKnown`). -/

namespace Drip

variable {m : Module} {last : Last} {s : State} {f : Func} {st : States}

/-! ## What is true of a good state -/

/-- What a task promised when it began, and the world as it was at some time since then -/
structure Last where
  results : Array UInt16
  since : World

/-- Registers: each one that is set holds a value of its type. -/
def Regs (m : Module) (w : World) (f : Func) (st : States) (values : Array Value) : Prop :=
  f.regs.size = values.size ∧
  ∀ (j : Nat) type v, stateOf st j ≠ .unset → m.reg f j = some type → values[j]? = some v → Has m w v type

/-- The functions that wait. `results` are those of the function above them, and `last` those of function 0. The results come
to a place where they have the right types, and the states after the call fit what the check knows there. -/
def StackGood (m : Module) (w : World) (last : Last) : Array UInt16 → List Frame → Prop
  | results, [] => results = last.results
  | results, f :: rest =>
    m.checkFunc f.func = true ∧ f.regs.size < f.func.regs.size ∧
    m.checkSpan f.func f.regs.size results results.size = true ∧
    (∃ st, fits (m.known f.func) (f.pc + 1) (callState st f.regs.size results.size) = true ∧
      ∀ (j : Nat) type v, stateOf st j ≠ .unset → m.reg f.func j = some type → f.regs[j]? = some v → Has m w v type) ∧
    StackGood m w last f.func.results rest

/-- All but the place in the code: the registers have the states `st`. -/
structure Fine (m : Module) (last : Last) (st : States) (s : State) : Prop where
  func : m.checkFunc s.func = true
  regs : Regs m s.world s.func st s.regs
  stack : StackGood m s.world last s.func.results s.stack
  world : WorldGood s.world
  places : PlacesGood m s.world s.places
  grows : Grows last.since s.world

/-- The registers have the states that the check knows at this instruction. -/
def Good (m : Module) (last : Last) (s : State) : Prop :=
  ∃ st, (m.known s.func)[s.pc]? = some (some st) ∧ Fine m last st s

/-- What a task asks for is there, and its inputs have the right types. -/
def Asking (m : Module) (s : State) : Rest → Prop
  | .asks op k inputs => ∃ i row, s.func.code[s.pc]? = some i ∧ i.op = op ∧ i.at = k ∧ m.row i = some row ∧
      Fit m s.world row.inputs inputs
  | .close n => ∃ x, s.world.scopes[n]? = some x ∧ x.path ≠ []
  | .undo => True

/-- Never `wrong`, and the results have the types that the first function promised. One that waits is good, so that it can go
on. -/
def EndGood (m : Module) (last : Last) : End → Prop
  | .wrong => False
  | .bug _ | .stopped => True
  | .done results w => WorldGood w ∧ Grows last.since w ∧ Results m w last.results results
  | .rest what s => Good m last s ∧ Asking m s what

/-- Either `P` holds for the result, or it ends in a good way. -/
def Ok (m : Module) (last : Last) (x : Run α) (P : α → Prop) : Prop :=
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

theorem sum_ok (ho : Has m w old type) (hv : Has m w v type) (ht : type = .int ∨ type = .num) :
    Ok m last (sum old v less) (Has m w · type) := by
  rcases ht with rfl | rfl <;> cases ho <;> cases hv
  · dsimp only [sum]
    generalize (if less then _ else _ : Int) = n
    unfold Drip.whole
    dsimp only
    split <;> first | exact Has.int | trivial
  · exact Has.num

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

/-! ## Changes by others -/

theorem Regs.grow (g : Grows w w') (h : Regs m w f st values) : Regs m w' f st values :=
  ⟨h.1, fun j type v hs ht hv => (h.2 j type v hs ht hv).grow g⟩

theorem StackGood.grow (g : Grows w w') :
    ∀ {results stack}, StackGood m w last results stack → StackGood m w' last results stack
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

theorem reg_some (h : m.reg f r = some type) : ∃ t, f.regs[r]? = some t ∧ m.ty t = some type := by
  simpa [Module.reg, Option.bind_eq_some_iff] using h

/-- Of each instruction that is known, the states that it leaves fit what is known where it leads. -/
theorem fits_regs (h : fits known k new = true) (hr : Regs m w f new values) :
    ∃ old, known[k]? = some (some old) ∧ Regs m w f old values := by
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

theorem Regs.get (h : Regs m w f st values) (hs : isSet st r = true) (hr : m.reg f r = some type) :
    ∃ v, values[r]? = some v ∧ Has m w v type := by
  obtain ⟨t, ht, _⟩ := reg_some hr
  have hlt : r < values.size := h.1 ▸ (Array.getElem?_eq_some_iff.mp ht).1
  exact ⟨values[r], Array.getElem?_eq_getElem hlt, h.2 r type _ (isSet_iff.mp hs) hr (Array.getElem?_eq_getElem hlt)⟩

/-- A register gets a value of its type, or holds nothing. -/
theorem Regs.set (h : Regs m w f st values)
    (hv : new = .unset ∨ ∀ type, m.reg f r = some type → Has m w v type) :
    Regs m w f (setState st r new) (values.setIfInBounds r v) := by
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
theorem Regs.update (h : Regs m w f st values) (hv : ∀ type, m.reg f r = some type → Has m w v type) :
    Regs m w f st (values.setIfInBounds r v) := by
  refine ⟨by simpa using h.1, fun j type w hs ht hw => ?_⟩
  rw [Array.getElem?_setIfInBounds] at hw
  split at hw
  · next e =>
    subst e
    split at hw
    · cases hw; exact hv type ht
    · cases hw
  · exact h.2 j type w hs ht hw

theorem Has.isThere (h : Has m w v type) : v.isThere = true := by cases h <;> rfl

namespace Fine

theorem get (g : Fine m last st s) (hs : isSet st r = true) (h : m.reg s.func r = some type) :
    Ok m last (s.get r) fun v => Has m s.world v type := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  simpa [State.get, hv, Ok, ht.isThere] using ht

theorem int (g : Fine m last st s) (hs : isSet st r = true) (h : m.reg s.func r = some .int) :
    Ok m last (s.int r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; simp [State.int, hv, Ok]

theorem num (g : Fine m last st s) (hs : isSet st r = true) (h : m.reg s.func r = some .num) :
    Ok m last (s.num r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; simp [State.num, hv, Ok]

theorem bool (g : Fine m last st s) (hs : isSet st r = true) (h : m.reg s.func r = some .bool) :
    Ok m last (s.bool r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; simp [State.bool, hv, Ok]

theorem text (g : Fine m last st s) (hs : isSet st r = true) (h : m.reg s.func r = some .text) :
    Ok m last (s.text r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; simp [State.text, hv, Ok]

theorem record (g : Fine m last st s) (hs : isSet st r = true) (h : m.reg s.func r = some (.record k)) :
    Ok m last (s.record r) fun row => Has m s.world (.record row) (.record k) := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht <;> simp only [State.record, hv, Ok]
  · exact .zeroRow
  · next h e => exact .row h e

theorem list (g : Fine m last st s) (hs : isSet st r = true) (h : m.reg s.func r = some (.list t)) :
    Ok m last (s.list r) fun xs => Has m s.world (.list xs) (.list t) := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; next h => simpa only [State.list, hv, Ok] using .list h

theorem map (g : Fine m last st s) (hs : isSet st r = true) (h : m.reg s.func r = some (.map k v)) :
    Ok m last (s.map r) fun xs => Has m s.world (.map xs) (.map k v) := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht; next hk hv' => simpa only [State.map, hv, Ok] using .map hk hv'

theorem key (g : Fine m last st s) (hs : isSet st r = true) (h : m.reg s.func r = some type)
    (hk : type.isKey = true) : Ok m last (s.key r) fun k => Has m s.world k.value type := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht <;> simp [Ty.isKey] at hk <;> simp [State.key, hv, Ok, Value.key?, Key.value] <;> constructor

theorem scope (g : Fine m last st s) (hs : isSet st r = true) (h : m.reg s.func r = some (.scope k)) :
    Ok m last (s.scope r) fun n => Has m s.world (.scope n) (.scope k) := by
  obtain ⟨v, hv, ht⟩ := g.regs.get hs h
  cases ht <;> simp only [State.scope, hv, Ok]
  · exact .noScope
  · next h hp => exact .scope h hp

/-- A scope that is used has the kind that its type says. -/
theorem use (g : Fine m last st s) (h : Has m s.world (.scope n) (.scope k)) :
    Ok m last (s.use n) fun x => s.world.scopes[n]? = some x ∧ m.path k.toNat = some x.path := by
  cases h with
  | noScope => simp only [State.use, g.world.zero, ite_true]; trivial
  | scope hn hp =>
    simp only [State.use, hn]
    split
    · trivial
    · exact ⟨rfl, hp⟩

theorem useIn (g : Fine m last st s) (hs : kind = 0 ∨ isSet st r = true) (h : m.ofKind s.func r kind = true) :
    Ok m last (s.useIn kind r) fun x => s.world.scopes[x.1]? = some x.2 ∧ m.path kind.toNat = some x.2.path := by
  unfold State.useIn
  by_cases e : kind = 0
  · obtain ⟨x, hx, hp⟩ := g.world.app
    subst e
    have h : Ok m last (s.use 1) fun x => s.world.scopes[1]? = some x ∧ m.path 0 = some x.path := by
      simp only [State.use, hx]
      split
      · trivial
      · exact ⟨rfl, by rw [hp, Module.path]; rfl⟩
    exact h.bind fun x hx => hx
  · simp only [e, ite_false]
    simp only [Module.ofKind, e, decide_false, Bool.false_or, beq_iff_eq] at h
    exact (g.scope (hs.resolve_left e) h).bind fun n hn => (g.use hn).bind fun x hx => hx

theorem pair (g : Fine m last st s) (sb : isSet st b = true) (sc : isSet st c = true)
    (hb : m.reg s.func b = some .int ∨ m.reg s.func b = some .bool ∨ ∃ k, m.reg s.func b = some (.scope k))
    (hc : m.reg s.func b = m.reg s.func c) : Ok m last (s.pair b c) fun _ => True := by
  rcases hb with hb | hb | ⟨k, hb⟩ <;>
  · obtain ⟨v, hv, ht⟩ := g.regs.get sb hb
    obtain ⟨w, hw, hu⟩ := g.regs.get sc (hc ▸ hb)
    cases ht <;> cases hu <;> simp [State.pair, hv, hw, Ok]

end Fine

theorem span_each (h : m.checkSpan f b types count = true) (j : Nat) (hj : j < count) :
    ∃ type, m.reg f (b + j) = some type ∧ types[j]?.bind m.ty = some type := by
  have h := all_true h j hj
  simp only [Bool.and_eq_true, beq_iff_eq] at h
  obtain ⟨type, ht⟩ := Option.isSome_iff_exists.mp h.1
  exact ⟨type, ht, h.2 ▸ ht⟩

theorem row_each {types : Array (Option Ty)} (h : m.checkRow f b types = true) (j : Nat) (hj : j < types.size) :
    ∃ type, m.reg f (b + j) = some type ∧ types[j]? = some (some type) := by
  have h := all_true h j hj
  simp only [Bool.and_eq_true, beq_iff_eq] at h
  obtain ⟨type, ht⟩ := Option.isSome_iff_exists.mp h.1
  exact ⟨type, ht, by rw [← h.2, ht]⟩

theorem reg_lt (h : m.reg f r = some type) : r < f.regs.size := by
  obtain ⟨t, ht, _⟩ := reg_some h
  exact (Array.getElem?_eq_some_iff.mp ht).1

namespace Fine

/-- `Q` is what the check says about the types of these registers. -/
theorem spanOf {Q : Nat → Ty → Prop} (g : Fine m last st s)
    (h : ∀ j, j < count → ∃ type, m.reg s.func (b + j) = some type ∧ Q j type)
    (hs : ∀ j, j < count → isSet st (b + j) = true) :
    Ok m last (s.span b count) fun xs => xs.size = count ∧ ∀ (j : Nat) v, xs[j]? = some v →
      ∃ type, Q j type ∧ Has m s.world v type := by
  have size : (s.regs.extract b (b + count)).size = count := by
    rw [Array.size_extract]
    cases count with
    | zero => omega
    | succ n =>
      obtain ⟨_, ht, _⟩ := h n (Nat.lt_succ_self n)
      have := g.regs.1 ▸ reg_lt ht
      omega
  have each : ∀ (j : Nat) v, (s.regs.extract b (b + count))[j]? = some v →
      ∃ type, Q j type ∧ Has m s.world v type := by
    intro j v hv
    have hj : j < count := size ▸ (Array.getElem?_eq_some_iff.mp hv).1
    obtain ⟨type, ht, hty⟩ := h j hj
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

theorem span (g : Fine m last st s) (h : m.checkSpan s.func b types count = true)
    (hs : ∀ j, j < count → isSet st (b + j) = true) :
    Ok m last (s.span b count) fun xs => xs.size = count ∧ ∀ (j : Nat) v, xs[j]? = some v →
      ∃ type, types[j]?.bind m.ty = some type ∧ Has m s.world v type := g.spanOf (span_each h) hs

theorem spanRow (g : Fine m last st s) (h : m.checkRow s.func b types = true)
    (hs : ∀ j, j < types.size → isSet st (b + j) = true) :
    Ok m last (s.span b types.size) (Fit m s.world types) := g.spanOf (row_each h) hs

/-! ## Going on -/

theorem steps (g : Fine m last st s) (n : Nat) : Fine m last st { s with steps := n } :=
  ⟨g.func, g.regs, g.stack, g.world, g.places, g.grows⟩

/-- Goes on at a place where the check knows no more than what is true. -/
theorem goOn (g : Fine m last st s) (hk : fits (m.known s.func) s.pc st = true) : Good m last s := by
  obtain ⟨old, hk, hr⟩ := fits_regs hk g.regs
  exact ⟨old, hk, g.func, hr, g.stack, g.world, g.places, g.grows⟩

theorem next (g : Fine m last st s) (hk : fits (m.known s.func) (s.pc + 1) st = true) :
    Ok m last s.next (Good m last) :=
  goOn (s := { s with pc := s.pc + 1 }) ⟨g.func, g.regs, g.stack, g.world, g.places, g.grows⟩ hk

theorem jump (g : Fine m last st s) (hk : fits (m.known s.func) i.at st = true) :
    Ok m last (s.jump i) (Good m last) :=
  goOn (s := { s with pc := i.at }) ⟨g.func, g.regs, g.stack, g.world, g.places, g.grows⟩ hk

/-- What `State.put` leaves. -/
theorem putThen {a : Nat} (g : Fine m last st s) (h : m.reg s.func a = some type) :
    Ok m last (s.put a v) (· = { s with regs := s.regs.setIfInBounds a v, pc := s.pc + 1 }) := by
  simp only [State.put, g.regs.1 ▸ reg_lt h, ite_true, Ok]

theorem set {a : Nat} (g : Fine m last st s) (h : m.reg s.func a = some type) (hv : Has m s.world v type) (pc : Nat) :
    Fine m last (setState st a new) { s with regs := s.regs.setIfInBounds a v, pc } :=
  ⟨g.func, g.regs.set (.inr fun type' h' => by rw [h] at h'; cases h'; exact hv), g.stack, g.world, g.places, g.grows⟩

theorem update {a : Nat} (g : Fine m last st s) (h : m.reg s.func a = some type) (hv : Has m s.world v type) (pc : Nat) :
    Fine m last st { s with regs := s.regs.setIfInBounds a v, pc } :=
  ⟨g.func, g.regs.update fun type' h' => by rw [h] at h'; cases h'; exact hv, g.stack, g.world, g.places, g.grows⟩

theorem clear (g : Fine m last st s) (a : Nat) : Fine m last (setState st a .unset) (s.clear a) :=
  ⟨g.func, g.regs.set (.inl rfl), g.stack, g.world, g.places, g.grows⟩

/-- `put` as the last thing that an instruction does. -/
theorem put {a : Nat} (g : Fine m last st s) (hk : fits (m.known s.func) (s.pc + 1) (setState st a new) = true)
    (h : m.reg s.func a = some type) (hv : Has m s.world v type) : Ok m last (s.put a v) (Good m last) := by
  simp only [State.put, g.regs.1 ▸ reg_lt h, ite_true, Ok]
  exact (g.set h hv _).goOn hk

/-- Several registers from `a` on get values of their types. -/
theorem putRow (g : Fine m last st s) (hk : fits (m.known s.func) (s.pc + 1) (rowState st a values.size) = true)
    (hsize : a + values.size ≤ s.func.regs.size)
    (hv : ∀ (j : Nat) v, values[j]? = some v → ∃ type, m.reg s.func (a + j) = some type ∧ Has m s.world v type) :
    Ok m last (s.putRow a values) (Good m last) := by
  simp only [State.putRow, g.regs.1 ▸ hsize, ite_true, Ok]
  refine goOn (st := rowState st a values.size) ⟨g.func, ⟨by simpa using g.regs.1, fun j type v hj ht hv' => ?_⟩, g.stack,
    g.world, g.places, g.grows⟩ hk
  simp only [Array.getElem?_mapIdx, Option.map_eq_some_iff] at hv'
  obtain ⟨old, ho, e⟩ := hv'
  by_cases h1 : a ≤ j ∧ j < a + values.size
  · have hlt : j - a < values.size := by omega
    obtain ⟨type', ht', h⟩ := hv (j - a) _ (Array.getElem?_eq_getElem hlt)
    rw [show a + (j - a) = j by omega] at ht'
    dsimp only at ht
    rw [ht] at ht'; cases ht'
    simp only [h1.1, ite_true, Array.getD_eq_getD_getElem?, Array.getElem?_eq_getElem hlt, Option.getD_some] at e
    exact e ▸ h
  · have : old = v := by
      split at e
      · rwa [Array.getD_eq_getD_getElem?, Array.getElem?_eq_none (by omega)] at e
      · exact e
    subst this
    refine g.regs.2 j type old (fun e => hj ?_) ht ho
    simp only [stateOf, rowState, Array.getD_eq_getD_getElem?, Array.getElem?_mapIdx] at e ⊢
    cases hx : st[j]? with
    | none => rfl
    | some x => simp only [hx, Option.getD_some] at e; subst e; simp [h1]

theorem leave (g : Fine m last st s) (h : Results m s.world s.func.results results) :
    Ok m last (s.leave results) (Good m last) := by
  have hs := g.stack
  unfold State.leave
  split
  · next e =>
    rw [e] at hs
    exact ⟨g.world, g.grows, (show s.func.results = last.results from hs) ▸ h⟩
  · next w rest e =>
    rw [e] at hs
    obtain ⟨hf, ha, hspan, ⟨st, hk, hr⟩, hrest⟩ := hs
    refine goOn (st := callState st w.regs.size s.func.results.size) ⟨hf, ⟨?_, fun j type v hj ht hv => ?_⟩, hrest, g.world, g.places, g.grows⟩ hk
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

theorem clear_put {a : Nat} : (s.clear a).put a v = s.put a v := by
  simp [State.clear, State.put]

/-! ## What the check says -/

theorem types_good (hm : m.check = true) {t : UInt16} (h : m.ty t = some type) :
    m.checkType t.toNat type = true := by
  exact (tables_good hm).types h

theorem func_good (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) : m.checkFunc f = true := by
  simp only [Module.check, Bool.and_eq_true, Array.all_eq_true] at hm
  obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
  exact e ▸ hm.2 k hlt

theorem func_regs (h : m.checkFunc f = true) : f.regs.size ≤ registers ∧ f.inputs.toNat ≤ f.regs.size := by
  simp only [Module.checkFunc, Module.checkShape, Bool.and_eq_true, decide_eq_true_eq] at h
  exact ⟨h.1.1.1.1.1.1.1.1.1.1, h.1.1.1.1.1.1.2⟩

theorem startFunc_good (hm : m.check = true) (h : m.startFunc k = some f) : m.checkFunc f = true := by
  obtain ⟨x, _, h⟩ := Option.bind_eq_some_iff.mp h
  exact func_good hm h

/-- One that is inside a scope has it in its first register. -/
theorem func_inside (h : m.checkFunc f = true) (hi : f.inside = true) :
    0 < f.inputs.toNat ∧ ∃ k, m.reg f 0 = some (.scope k) := by
  simp only [Module.checkFunc, Module.checkShape, Bool.and_eq_true] at h
  have h := h.1.1.2
  simp only [hi, Bool.not_true, Bool.false_or, Bool.and_eq_true, bne_iff_ne, ne_eq] at h
  refine ⟨Nat.pos_of_ne_zero fun e => h.1 (UInt8.toNat_inj.mp e), ?_⟩
  have h := h.2
  split at h
  · next k e => exact ⟨k, e⟩
  · cases h

theorem func_entry (h : m.checkFunc f = true) : fits (m.known f) 0 f.entry = true := by
  simp only [Module.checkFunc, Module.checkKnown, Bool.and_eq_true] at h
  exact h.2.1.2

/-- What is true at the start of a function that another one calls -/
theorem Fine.enter (g : Fine m last st s) {f : Func} (hf : m.checkFunc f = true) (ha : a < s.func.regs.size)
    (hres : m.checkSpan s.func a f.results f.results.size = true)
    (hk : fits (m.known s.func) (s.pc + 1) (callState st a f.results.size) = true) (hsize : inputs.size = f.inputs.toNat)
    (hin : ∀ (j : Nat) v, inputs[j]? = some v → ∃ type, m.reg f j = some type ∧ Has m s.world v type) :
    Good m last (s.enter a f inputs) := by
  have hregs := func_regs hf
  have hlt := g.regs.1 ▸ ha
  have hkept : (s.regs.extract 0 a).size = a := by rw [Array.size_extract]; omega
  refine Fine.goOn (st := f.entry) ⟨hf, ⟨?_, fun j type v hj ht hv => ?_⟩, ⟨g.func, ?_, ?_, ⟨st, ?_, ?_⟩, g.stack⟩,
    g.world, g.places, g.grows⟩ (func_entry hf)
  · simp only [State.enter, fill, Array.size_append, Array.size_replicate]; omega
  · dsimp only [State.enter] at ht hv
    by_cases h1 : j < f.inputs.toNat
    · simp only [fill, Array.getElem?_append, hsize, h1, ite_true] at hv
      obtain ⟨type', hty, h⟩ := hin j v hv
      rw [hty] at ht
      cases ht; exact h
    · exact absurd (by
        simp only [stateOf, Func.entry, Array.getD_eq_getD_getElem?, Array.getElem?_mapIdx]
        cases f.regs[j]? <;> simp [h1]) hj
  · rw [hkept]; exact ha
  · rw [hkept]; exact hres
  · rw [hkept]; exact hk
  · intro j type v hj ht hv
    rw [Array.getElem?_extract] at hv
    split at hv
    · rw [Nat.zero_add] at hv; exact g.regs.2 j type v hj ht hv
    · cases hv

/-- Two rows of the same types, by their places -/
theorem same_row (h : m.sameTypes a b = true) : a.size = b.size ∧ ∀ (j : Nat), a[j]?.bind m.ty = b[j]?.bind m.ty := by
  have h : a.map m.ty = b.map m.ty := by simpa [Module.sameTypes] using h
  refine ⟨by simpa using congrArg Array.size h, fun j => ?_⟩
  have := congrArg (·[j]?) h
  simp only [Array.getElem?_map] at this
  cases ha : a[j]? <;> cases hb : b[j]? <;> simp_all

theorem along_there (hm : m.check = true) (h : m.along case = some types) : ∀ t ∈ types, (m.ty t).isSome = true := by
  unfold Module.along at h
  split at h
  · cases h; exact fun t ht => by simp at ht
  · obtain ⟨x, hx, e⟩ := Option.map_eq_some_iff.mp h
    exact e ▸ (tables_good hm).fields hx

/-- What the check says of each function that a value can be -/
theorem case_good (hm : m.check = true) {k n : Nat} {of : Values} (hv : m.values[k]? = some of) (hc : of.cases[n]? = some case) :
    ∃ f types, m.funcs[case.func.toNat]? = some f ∧ m.along case = some types ∧ f.inputs.toNat = types.size + of.inputs.size ∧
      m.sameTypes (f.regs.extract 0 f.inputs.toNat) (types ++ of.inputs) = true ∧ m.sameTypes f.results of.results = true ∧
      ∀ j, j < of.inputs.size → of.lent.getD j false = true → f.lent.getD (types.size + j) false = true := by
  simp only [Module.check, Module.checkFunctions, Bool.and_eq_true] at hm
  have := Array.all_eq_true_iff_forall_mem.mp hm.1.2.1 _ (Array.mem_of_getElem? hv)
  simp only [Module.checkValues, Bool.and_eq_true] at this
  have := Array.all_eq_true_iff_forall_mem.mp this.2 _ (Array.mem_of_getElem? hc)
  obtain ⟨f, hf, h⟩ := (Option.any_eq_true _ _).mp this
  obtain ⟨types, ht, h⟩ := (Option.any_eq_true _ _).mp h
  simp only [Bool.and_eq_true, beq_iff_eq] at h
  refine ⟨f, types, hf, ht, h.1.1.1.2, h.1.1.2, h.1.2, fun j hj hl => ?_⟩
  simpa [hl] using all_true h.2 j hj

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
    ∃ i, f.code[pc]? = some i ∧ m.checkIns f pc i = true ∧ (!f.inside || i.keeps) = true ∧
      Leads (m.known f) (m.waysOn f pc i st) := by
  simp only [Module.checkFunc, Module.checkKnown, Bool.and_eq_true, beq_iff_eq] at h
  obtain ⟨⟨_, hi⟩, ⟨hsize, _⟩, hw⟩ := h
  have hlt : pc < f.code.size := hsize ▸ (Array.getElem?_eq_some_iff.mp hk).1
  refine ⟨f.code[pc], Array.getElem?_eq_getElem hlt, all_true hi pc hlt, ?_⟩
  rw [← leads_if]
  change Leads _ (m.ways f pc f.code[pc] st)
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

theorem is_some {r : Nat} (h : m.is f r t = true) : ∃ type, t = some type ∧ m.reg f r = some type := by
  simp only [Module.is, Bool.and_eq_true, beq_iff_eq] at h
  obtain ⟨type, ht⟩ := Option.isSome_iff_exists.mp h.1
  exact ⟨type, ht, h.2.trans ht⟩

theorem item_some (h : m.itemOf t = some type) : ∃ item, t = some (.list item) ∧ m.ty item = some type := by
  unfold Module.itemOf at h
  split at h
  · exact ⟨_, rfl, h⟩
  · cases h

theorem record_some (h : m.recordOf t = some (r, types)) : t = some (.record r) ∧ m.fieldsOf r = some types := by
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

theorem mem_insert {xs : Array α} {k : Nat} (h : x ∈ xs.insertIdxIfInBounds k v) : x ∈ xs ∨ x = v := by
  unfold Array.insertIdxIfInBounds at h
  split at h
  · rcases Array.mem_insertIdx.mp h with h | h
    · exact .inr h
    · exact .inl h
  · exact .inl h

/-- What the other tasks and the engine do leaves a task good. -/
theorem Fine.grow (g : Fine m last st s) (gr : Grows s.world w) (hw : WorldGood w) : Fine m last st { s with world := w } :=
  ⟨g.func, g.regs.grow gr, g.stack.grow gr, hw, g.places.grow gr, g.grows.trans gr⟩

/-- A field of a record, also of the zero row. -/
theorem Fine.field (g : Fine m last st s) {r : UInt16} {types : Array UInt16} {t : UInt16}
    (hr : m.fieldsOf r = some types) (ht : types[k]? = some t) (hty : m.ty t = some type)
    (hx : Has m s.world x (.record r)) : Ok m last (m.field s types k x) fun v => Has m s.world v type := by
  cases hx with
  | zeroRow =>
    refine (Ok.need ht).bind fun _ e => ?_
    subst e
    exact zero_has hty
  | @row n row _ hn hs =>
    obtain ⟨_, types', hr', hf⟩ := g.world.rows n row hn
    obtain ⟨u, type', hu, hty', hs⟩ := same_field hs hr' hr ht hty
    have hlt := hf.1 ▸ (Array.getElem?_eq_some_iff.mp hu).1
    have hv := Array.getElem?_eq_getElem hlt
    simp only [Module.field, hn, Option.bind_some, hv]
    exact (hf.2 _ u type' _ hu hty' hv).same hs

theorem list_mem (h : Has m w (.list xs) (.list t)) (hty : m.ty t = some type) : ∀ x ∈ xs, Has m w x type := by
  cases h; next h => exact h type hty

theorem map_key (h : Has m w (.map xs) (.map k v)) (hty : m.ty k = some type) :
    ∀ x ∈ xs, Has m w x.1.value type := by
  cases h; next h _ => exact h type hty

theorem map_value (h : Has m w (.map xs) (.map k v)) (hty : m.ty v = some type) :
    ∀ x ∈ xs, Has m w x.2 type := by
  cases h; next h => exact h type hty

/-- A list whose items all come from good places. -/
theorem list_has (h : ∀ type, m.ty t = some type → ∀ x ∈ xs, Has m w x type) : Has m w (.list xs) (.list t) :=
  .list h

/-- The texts in a list of them -/
theorem texts_good (h : ∀ x ∈ xs, Has m w x .text) : Ok m last (textsIn xs) fun _ => True :=
  Ok.each fun x hx => by cases h x (Array.mem_toList_iff.mp hx); trivial

/-- **What a task asked for comes, and it can go on**: any values of the right types. -/
theorem answer_good (g : Good m last s) (h : s.answer m results = some s')
    (hr : ∀ i row, s.func.code[s.pc]? = some i → m.row i = some row → Fit m s.world row.results results) : Good m last s' := by
  obtain ⟨st, hknown, g⟩ := g
  obtain ⟨i, hi, hc, _, hw⟩ := func_ins g.func hknown
  simp only [State.answer, hi, Option.bind_eq_bind, Option.bind_some, Option.bind_eq_some_iff] at h
  obtain ⟨row, hrow, h⟩ := h
  split at h
  · cases h
    have hr := hr i row hi hrow
    have asks : ((m.reg s.func i.row).isSome = true ∧ m.checkRow s.func i.row row.results = true) ∧
        fits (m.known s.func) (s.pc + 1) (callState st i.row row.results.size) = true := by
      cases hop : i.op <;> simp only [Module.row, hop] at hrow <;> try (cases hrow; done)
      all_goals
        simp only [Module.checkIns, Module.waysOn, Module.row, hop, hrow, Bool.and_eq_true, leads_if, leads_one] at hc hw
        exact ⟨⟨hc.1.1.2, hc.1.2.1⟩, hw.2⟩
    obtain ⟨⟨ha, hres⟩, hk⟩ := asks
    obtain ⟨_, ha⟩ := Option.isSome_iff_exists.mp ha
    have hlt := g.regs.1 ▸ reg_lt ha
    have hkept : (s.regs.extract 0 i.row).size = i.row := by rw [Array.size_extract]; omega
    refine Fine.goOn (st := callState st i.row row.results.size) ⟨g.func, ⟨?_, fun j type v hj ht hv => ?_⟩, g.stack,
      g.world, g.places, g.grows⟩ hk
    · have : i.row + results.size ≤ s.func.regs.size := by
        rw [hr.1]
        cases hn : row.results.size with
        | zero => have := reg_lt ha; omega
        | succ n =>
          obtain ⟨_, ht, _⟩ := row_each hres n (by omega)
          have := reg_lt ht
          omega
      have := g.regs.1
      simp only [fill, Array.size_append, Array.size_replicate, hkept]; omega
    · dsimp only at ht hv
      by_cases h1 : j < i.row
      · refine g.regs.2 j type v (callState_kept h1 hj) ht ?_
        simp only [fill, Array.getElem?_append, Array.size_append, hkept, h1, Nat.lt_add_right, ite_true,
          Array.getElem?_extract] at hv
        split at hv
        · rwa [Nat.zero_add] at hv
        · cases hv
      · by_cases h2 : j < i.row + results.size
        · simp only [fill, Array.getElem?_append, Array.size_append, hkept, h1, h2, ite_true, ite_false] at hv
          obtain ⟨type', hty, hv'⟩ := hr.2 _ _ hv
          obtain ⟨type'', ht', hty'⟩ := row_each hres (j - i.row) (by have := hr.1; omega)
          rw [show i.row + (j - i.row) = j by omega, ht] at ht'
          rw [hty] at hty'; cases ht'; cases hty'; exact hv'
        · exact absurd (callState_after (by have := hr.1; omega)) hj
  · cases h

/-! ## Telling -/

theorem tell_checked (hm : m.check = true) {k : Nat} (h : m.tells[k]? = some t) : m.checkTell t = true := by
  simp only [Module.check, Module.checkTables, Bool.and_eq_true] at hm
  exact Array.all_eq_true_iff_forall_mem.mp hm.1.1.2.1.1.1.2.2 _ (Array.mem_of_getElem? h)

/-- An input that somebody hears is a value of its type, or the name of a start that is there, where an `int` is. -/
def HeardGood (m : Module) (w : World) (x : Input) : Heard → Prop
  | .value v => ∃ type, m.ty x.type = some type ∧ Has m w v type
  | .start name => m.ty x.type = some .int ∧ ∃ start ∈ m.starts, start.name = name

theorem give_good (h : m.checkInput x = true) (hg : x.given = some given) :
    ∃ what, m.give x.type given = some what ∧ HeardGood m w x what := by
  obtain ⟨type, hty, h⟩ := Option.any_eq_true _ _ |>.mp h
  simp only [hg] at h
  cases given <;> simp only [Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at h
  case zero => exact ⟨_, rfl, type, hty, zero_has hty⟩
  case int => exact ⟨_, rfl, type, hty, h ▸ .int⟩
  case num => exact ⟨_, rfl, type, hty, h ▸ .num⟩
  case bool => exact ⟨_, rfl, type, hty, h ▸ .bool⟩
  case text k =>
    obtain ⟨rfl, h⟩ := h
    exact ⟨.value (.text m.texts[k.toNat]), by simp only [Module.give, Array.getElem?_eq_getElem h, Option.map_some],
      _, hty, .text⟩
  case start k =>
    exact ⟨.start m.starts[k.toNat].name, by simp only [Module.give, Array.getElem?_eq_getElem h.2, Option.map_some],
      h.1 ▸ hty, _, Array.getElem_mem h.2, rfl⟩

theorem hear_good : ∀ {xs : List Input} {own : List Value}, (∀ x ∈ xs, m.checkInput x = true) →
    own.length = (xs.filter (·.given.isNone)).length →
    (∀ (j : Nat) v, own[j]? = some v → ∃ x type, (xs.filter (·.given.isNone))[j]? = some x ∧ m.ty x.type = some type ∧ Has m w v type) →
    ∃ told, m.hear xs own = some told ∧ told.map (·.1) = xs ∧ ∀ p ∈ told, HeardGood m w p.1 p.2
  | [], [], _, _, _ => ⟨[], rfl, rfl, fun _ h => by cases h⟩
  | [], _ :: _, _, h, _ => by simp at h
  | x :: xs, own, hx, hsize, hv => by
    cases hg : x.given with
    | some given =>
      simp only [List.filter_cons, hg, Option.isNone_some, Bool.false_eq_true, ite_false] at hsize hv
      obtain ⟨what, e, h⟩ := give_good (w := w) (hx x (.head _)) hg
      obtain ⟨told, e', h1, h2⟩ := hear_good (fun y hy => hx y (.tail _ hy)) hsize hv
      refine ⟨(x, what) :: told, by simp [Module.hear, hg, e, e'], by simp [h1], fun p hp => ?_⟩
      rcases List.mem_cons.mp hp with rfl | hp
      · exact h
      · exact h2 p hp
    | none =>
      simp only [List.filter_cons, hg, Option.isNone_none, ite_true] at hsize hv
      cases own with
      | nil => simp at hsize
      | cons v own =>
        obtain ⟨y, type, hy, hty, h⟩ := hv 0 v rfl
        cases hy
        obtain ⟨told, e', h1, h2⟩ := hear_good (fun y hy => hx y (.tail _ hy)) (by simpa using hsize)
          (fun j v hj => hv (j + 1) v hj)
        refine ⟨(x, .value v) :: told, by simp [Module.hear, hg, e'], by simp [h1], fun p hp => ?_⟩
        rcases List.mem_cons.mp hp with rfl | hp
        · exact ⟨type, hty, h⟩
        · exact h2 p hp

/-- **Whoever is told something gets every input, and each has its type**, from the table or from a register. -/
theorem told_good (hm : m.check = true) (g : Good m last s) (hi : s.func.code[s.pc]? = some i) (hop : i.op = .Tell) :
    ∃ tell told, m.tells[i.at]? = some tell ∧ m.told s i = .ok told ∧ told.map (·.1) = tell.inputs.toList ∧
      ∀ p ∈ told, HeardGood m s.world p.1 p.2 := by
  obtain ⟨st, hknown, g⟩ := g
  obtain ⟨i', hi', hc, _, hw⟩ := func_ins g.func hknown
  cases hi.symm.trans hi'
  cases ht : m.tells[i.at]? with
  | none => simp [Module.checkIns, Module.row, hop, ht] at hc
  | some tell =>
    have hr : m.row i = some { results := #[], inputs := (tell.inputs.filter (·.given.isNone)).map (m.ty ·.type) } := by
      simp only [Module.row, hop, ht, Option.map_some]
    simp only [Module.checkIns, Module.waysOn, hop, hr, Bool.and_eq_true, leads_if, leads_one] at hc hw
    have hs : Ok m last (s.span (i.row + 1) _) (Fit m s.world _) := g.spanRow hc.1.2.2 (all_true hw.1)
    have hall := tell_checked hm ht
    simp only [Module.checkTell, Bool.and_eq_true] at hall
    have hall := Array.all_eq_true_iff_forall_mem.mp hall.1.2
    cases e : s.span (i.row + 1) ((tell.inputs.filter (·.given.isNone)).map (m.ty ·.type)).size with
    | error end_ =>
      have wrong : end_ = .wrong := by unfold State.span at e; dsimp only at e; split at e <;> cases e; rfl
      subst wrong
      rw [e] at hs
      exact hs.elim
    | ok own =>
      rw [e] at hs
      obtain ⟨told, h, h1, h2⟩ := hear_good (m := m) (w := s.world) (xs := tell.inputs.toList) (own := own.toList)
        (fun x hx => hall x (Array.mem_toList_iff.mp hx)) (by rw [← Array.toList_filter]; simpa only [Array.length_toList, Array.size_map] using hs.1) fun j v hv => by
          obtain ⟨type, hj, h⟩ := hs.2 j v (by simpa using hv)
          rw [Array.getElem?_map, Option.map_eq_some_iff] at hj
          obtain ⟨x, hj, hty⟩ := hj
          exact ⟨x, type, by rw [← Array.toList_filter, Array.getElem?_toList]; exact hj, hty, h⟩
      refine ⟨tell, told, rfl, ?_, h1, h2⟩
      unfold Module.told
      rw [ht, hr]
      show (s.span (i.row + 1) _ >>= fun own => need (m.hear tell.inputs.toList own.toList)) = _
      rw [e]
      show need (m.hear tell.inputs.toList own.toList) = _
      rw [h]; rfl

/-- What a start is told, but for the number for the engine, is all that its function takes after its scope, in this order. -/
theorem told_start (hm : m.check = true) {j : Nat} (ht : m.tells[j]? = some tell) (hs : tell.to = .start k) :
    ∃ f, m.startFunc k.toNat = some f ∧
      (tell.inputs.filter (·.number != 0)).map (m.ty ·.type) = (f.takes m).extract f.inside.toNat f.inputs.toNat := by
  have h := tell_checked hm ht
  simp only [Module.checkTell, hs, Bool.and_eq_true] at h
  obtain ⟨f, hf, h⟩ := Option.any_eq_true _ _ |>.mp h.2.2
  simp only [Bool.and_eq_true, beq_iff_eq] at h
  exact ⟨f, hf, h.2⟩

/-- One step from a good state is a good state or a good end. -/
theorem step_good (hm : m.check = true) (g : Good m last s) : Ok m last (m.step s) (Good m last) := by
  obtain ⟨st, hknown, g⟩ := g
  obtain ⟨i, hi, hc, _, hw⟩ := func_ins g.func hknown
  unfold Module.step
  simp only [hi]
  unfold Module.checkIns at hc
  unfold Module.waysOn at hw
  cases hop : i.op <;> simp only [hop] at hc hw ⊢ <;>
    try simp only [Bool.and_eq_true, Bool.or_eq_true, beq_iff_eq, bne_iff_ne, decide_eq_true_eq, leads_if, leads_nil, leads_one,
      leads_two] at hc hw
  case Int => exact g.put hw hc .int
  case IntK => exact (Ok.need (Array.getElem?_eq_getElem hc.2)).bind fun _ _ => g.put hw hc.1.1 .int
  case Num => exact (Ok.need (Array.getElem?_eq_getElem hc.2)).bind fun _ _ => g.put hw hc.1.1 .num
  case Bool => exact g.put hw hc.1 .bool
  case Text => exact (Ok.need (Array.getElem?_eq_getElem hc.2)).bind fun _ _ => g.put hw hc.1.1 .text
  case Move | MoveW =>
    obtain ⟨type, hb, ha⟩ := is_some hc
    exact (g.get hw.1 hb).bind fun _ hv => g.put hw.2 ha hv
  case Lend | LendW =>
    obtain ⟨type, hb, ha⟩ := is_some hc.1
    exact (g.get hw.1.1 hb).bind fun _ hv => g.put hw.2 ha hv
  case Take | TakeW =>
    obtain ⟨type, hb, ha⟩ := is_some hc
    exact (g.get (owned_set hw.1.2) hb).bind fun _ hv => (g.clear i.moves.2).put hw.2 ha hv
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
  case EqI =>
    refine (g.pair hw.1.1 hw.1.2 ?_ hc.2).bind fun _ _ => g.put hw.2 hc.1.1 .bool
    rcases hc.1.2 with (h | h) | h
    · exact .inl h
    · exact .inr (.inl h)
    · split at h
      · next h' => exact .inr (.inr ⟨_, h'⟩)
      · cases h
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
      obtain ⟨⟨⟨ha, hres⟩, hspan⟩, _⟩ := hc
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
        exact (g.steps n).enter (func_good hm hf) (reg_lt ha) hres hw.2 hsize hxs
    · cases hc
  case NewF =>
    split at hc
    · next case types hcase =>
      simp only [hcase, leads_if, leads_one] at hw
      obtain ⟨of, _, ha, _⟩ := case_some hcase
      refine (Ok.need hcase).bind fun _ e => ?_
      subst e
      refine (g.span hc.2 (all_true hw.1)).bind fun xs ⟨hsize, hxs⟩ => g.put hw.2 ha ?_
      refine .func (ha ▸ hcase) hsize.symm fun j t type v ht hty hv => ?_
      obtain ⟨type', hty', h⟩ := hxs j v hv
      simp only [ht, Option.bind_some, hty, Option.some.injEq] at hty'
      exact hty' ▸ h
    · simp at hc
  case CallF =>
    split at hc
    · next of hof =>
      simp only [hof, leads_if, leads_one] at hw
      simp only [Bool.and_eq_true] at hc
      obtain ⟨_, ⟨hres, hfunc⟩, hspan⟩ := hc
      obtain ⟨⟨hset, hgive⟩, hk⟩ := hw
      split at hfunc
      · next at_ hreg =>
        have hat : at_.toNat = i.at := by simpa using hfunc
        have ha : i.row < s.func.regs.size := by have := reg_lt hreg; omega
        refine (Ok.need hof).bind fun _ e => ?_
        rw [e]
        obtain ⟨v, hv, hty⟩ := g.regs.get hset hreg
        rw [hv]
        cases hty with
        | noFunc => trivial
        | @func _ k case types along hcase hsize hall =>
          obtain ⟨_, x, e, hx, hc', ht⟩ := case_some hcase
          cases e
          rw [hat, hof] at hx; cases hx
          obtain ⟨f, types', hf, ht', hn, hin, hout, _⟩ := case_good hm hof hc'
          rw [ht] at ht'; cases ht'
          obtain ⟨hs1, hs2⟩ := same_row hin
          obtain ⟨hr1, hr2⟩ := same_row hout
          have hgood := func_good hm hf
          refine (Ok.need (a := f) (by rw [hc', Option.bind_some, hf])).bind fun _ e => ?_
          rw [e]
          split
          · trivial
          · refine Ok.useSteps fun n => ?_
            split
            · trivial
            · refine ((g.steps n).span hspan fun j hj => ?_).bind fun xs ⟨hxsize, hxs⟩ => ?_
              · have := all_true hgive j hj
                rw [isSet_iff]
                intro e
                simp [e, mayGive] at this
              refine (g.steps n).enter hgood ha ?_ (by rw [hr1]; exact hk) (by simp [hxsize, ← hsize, hn]) fun j v hv => ?_
              · simp only [Module.checkSpan] at hres ⊢; rw [hr1]; simp only [hr2]; exact hres
              · have hlt : j < f.inputs.toNat := by
                  have := (Array.getElem?_eq_some_iff.mp hv).1
                  simp only [Array.size_append, hxsize, ← hsize] at this; omega
                have hreg : m.reg f j = (types ++ of.inputs)[j]?.bind m.ty := by
                  rw [← hs2 j, Array.getElem?_extract]
                  have := (func_regs hgood).2
                  simp only [Module.reg, Nat.zero_add]
                  rw [ite_eq_left (by omega)]
                rw [hreg]
                rw [Array.getElem?_append] at hv ⊢
                rw [← hsize] at hv
                split at hv
                · next h1 =>
                  simp only [h1, ite_true]
                  have h2 := Array.getElem?_eq_getElem h1
                  obtain ⟨type, hty⟩ := Option.isSome_iff_exists.mp (along_there hm ht _ (Array.mem_of_getElem? h2))
                  exact ⟨type, by rw [h2]; exact hty, hall j _ type v h2 hty hv⟩
                · next h1 =>
                  simp only [h1, ite_false]
                  exact hxs _ v hv
      · cases hfunc
    · simp at hc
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
      have good := g.world.push (row := { mod := m, record := r, fields := xs, part := s.world.part }) hm hrec ⟨hsize.symm,
        fun j t type v ht hty hv => by
          obtain ⟨type', hty', h⟩ := hxs j v hv
          simp only [ht, Option.bind_some, hty, Option.some.injEq] at hty'
          exact hty' ▸ h⟩
      obtain ⟨_, _, ht⟩ := reg_some ha
      refine (g.grow grows_push good).put hw.2 ha ?_
      simp only [Array.size_push]
      exact .row (row := { mod := m, record := r, fields := xs, part := s.world.part }) (by simp [World.push]) (Same.rfl (tables_good hm) ht)
    · cases hc
  case NoRow =>
    split
    · next ha => exact g.put hw ha .noScope
    · next ha => exact g.put hw ha .noFunc
    · next ha hb =>
      have : ∃ r, m.reg s.func i.a.toNat = some (.record r) := by
        rcases hc with (hc | hc) | hc <;> split at hc
        · next h => exact ⟨_, h⟩
        · cases hc
        · next h => exact absurd h (ha _)
        · cases hc
        · next h => exact absurd h (hb _)
        · cases hc
      obtain ⟨r, hr⟩ := this
      exact g.put hw hr .zeroRow
  case GetF =>
    obtain ⟨type, hfield, ha⟩ := is_some hc.2
    obtain ⟨r, types, t, hr, ht, hty⟩ := field_some hfield
    obtain ⟨hb, hrec⟩ := record_some hr
    refine (Ok.need hr).bind fun _ e => ?_
    subst e
    exact (g.get hw.1 hb).bind fun x hx => (g.field hrec ht hty hx).bind fun v hv => g.put hw.2 ha hv
  case SetF =>
    obtain ⟨type, hfield, hb⟩ := is_some hc.1.2
    obtain ⟨r, types, t, hr, ht, hty⟩ := field_some hfield
    obtain ⟨ha, hrec⟩ := record_some hr
    refine (g.get hw.1.2 hb).bind fun v hv => (g.record hw.1.1 ha).bind fun row hrow => ?_
    cases hrow with
    | zeroRow => trivial
    | @row n row _ hn hs =>
      obtain ⟨_, types', hr', hf⟩ := g.world.rows n row hn
      obtain ⟨u, type', hu, hty', hs⟩ := same_field hs hr' hrec ht hty
      have hlt := hf.1 ▸ (Array.getElem?_eq_some_iff.mp hu).1
      have hold := Array.getElem?_eq_getElem hlt
      obtain ⟨good, gr⟩ := setField_good g.world hn hr' hold (v := v) fun t'' type'' h1 h2 => by
        rw [hu] at h1; cases h1
        rw [hty'] at h2; cases h2
        exact hv.same hs.symm
      simp only [hn, Option.bind_some, hold]
      exact (g.grow gr good).next hw.2
  case AddF =>
    obtain ⟨type, hfield, hb⟩ := is_some hc.1.1.1.2
    obtain ⟨r, types, t, hr, ht, hty⟩ := field_some hfield
    obtain ⟨ha, hrec⟩ := record_some hr
    have number : type = .int ∨ type = .num := by rcases hc.1.1.2 with h | h <;> (rw [hb] at h; cases h; simp)
    refine (g.get hw.1.2 hb).bind fun v hv => (g.record hw.1.1 ha).bind fun row hrow => ?_
    cases hrow with
    | zeroRow => trivial
    | @row n row _ hn hs =>
      obtain ⟨_, types', hr', hf⟩ := g.world.rows n row hn
      obtain ⟨u, type', hu, hty', hs⟩ := same_field hs hr' hrec ht hty
      have hlt := hf.1 ▸ (Array.getElem?_eq_some_iff.mp hu).1
      have hold := Array.getElem?_eq_getElem hlt
      simp only [hn, Option.bind_some, hold]
      refine (sum_ok ((hf.2 _ u type' _ hu hty' hold).same hs) hv number).bind fun v hv => ?_
      obtain ⟨good, gr⟩ := setField_good g.world hn hr' hold (v := v) fun t'' type'' h1 h2 => by
        rw [hu] at h1; cases h1
        rw [hty'] at h2; cases h2
        exact hv.same hs.symm
      exact (g.grow gr good).next hw.2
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
    have each : ∀ x ∈ xs.toList, Ok m last (m.field { s with steps := n } types i.at x) fun v => Has m s.world v type :=
      fun x hx => g.field hrec ht hty (list_mem hxs hu _ (Array.mem_toList_iff.mp hx))
    rcases hc.2 with ha' | ha' <;> rw [ha'] at ha <;> cases ha <;> simp only [ha']
    · refine (Ok.fold fun x hx _ => (each x hx).bind fun v hv => ?_).bind fun _ _ => g.put hw.2 ha' .int
      cases hv; exact Ok.whole
    · refine (Ok.fold fun x hx _ => (each x hx).bind fun v hv => ?_).bind fun _ _ => g.put hw.2 ha' .num
      cases hv; trivial
  case SortL =>
    obtain ⟨t, ha, hty⟩ := item_some hc.1
    have ⟨u, hb⟩ : ∃ u, m.reg s.func i.b.toNat = some (.list u) := by
      have h := hc.2
      cases e : m.itemOf (m.reg s.func i.b.toNat) with
      | none => rw [e] at h; cases h
      | some t => exact (item_some e).imp fun _ h => h.1
    refine (g.list hw.1 hb).bind fun _ _ => Ok.useSteps fun n =>
      (g.steps n).put hw.2 ha (.list fun type hty' x hx => ?_)
    obtain ⟨_, _, e⟩ := Array.mem_map.mp hx
    rw [hty] at hty'; cases hty'; exact e ▸ .int
  case SetL | Insert =>
    obtain ⟨type, hitem, hv⟩ := is_some hc.1
    obtain ⟨t, ha, hty⟩ := item_some hitem
    refine (g.int hw.1.1.1 hc.2).bind fun _ _ => (g.get hw.1.1.2 hv).bind fun v hv' =>
      (g.list (owned_set hw.1.2) ha).bind fun xs hxs => ?_
    have new : ∀ ys : Array Value, (∀ x ∈ ys, x ∈ xs ∨ x = v) → Has m s.world (.list ys) (.list t) := by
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
          Has m s.world (.map ys) (.map k v) := by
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
    refine (g.text hw.1.1.1 hc.1.1.2).bind fun _ _ => (g.int hw.1.1.2 hc.1.2).bind fun _ _ =>
      (g.int hw.1.2 hc.2).bind fun _ _ => Ok.useSteps fun n => ?_
    split
    · exact (g.steps n).put hw.2 hc.1.1.1 .text
    · trivial
  case SplitT =>
    obtain ⟨t, ha, hty⟩ := item_some hc.1.1
    refine (g.text hw.1.1 hc.1.2).bind fun _ _ => (g.text hw.1.2 hc.2).bind fun _ _ => Ok.useSteps fun n =>
      (g.steps n).put hw.2 ha (.list fun type hty' x hx => ?_)
    obtain ⟨_, _, e⟩ := Array.mem_map.mp hx
    rw [hty] at hty'; cases hty'; exact e ▸ .text
  case CharT =>
    refine (g.int hw.1 hc.2).bind fun _ _ => ?_
    split
    · exact g.put hw.2 hc.1 .text
    · trivial
  case CodesT =>
    obtain ⟨t, ha, hty⟩ := item_some hc.1
    refine (g.text hw.1 hc.2).bind fun _ _ => Ok.useSteps fun n =>
      (g.steps n).put hw.2 ha (.list fun type hty' x hx => ?_)
    obtain ⟨_, _, e⟩ := Array.mem_map.mp hx
    rw [hty] at hty'; cases hty'; exact e ▸ .int
  case ReadN =>
    exact (g.text hw.1 hc.2).bind fun _ _ => Ok.useSteps fun n => (g.steps n).put hw.2 hc.1 .num
  case Now =>
    obtain ⟨_, hc⟩ := hc
    refine Ok.useSteps fun n => ?_
    split at hc
    · next e => simp only [e]; exact (g.steps n).put hw.2 (beq_iff_eq.mp hc) .int
    · next e =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      have hw' := hw.1.resolve_left (by simp [e])
      simp only [e]
      exact ((g.steps n).int hw'.1 hc.1.2).bind fun _ _ => ((g.steps n).int hw'.2 hc.2).bind fun _ _ =>
        (g.steps n).put hw.2 hc.1.1 .int
    · next e => simp only [e]; exact (g.steps n).put hw.2 (beq_iff_eq.mp hc) .num
    · cases hc
  case GetS =>
    obtain ⟨_, hc⟩ := hc
    split at hc
    · next state types hs =>
      simp only [hs, leads_if, leads_one] at hw
      simp only [Bool.and_eq_true] at hc
      obtain ⟨p, old, j, hp, hold, hsame⟩ := g.places _ _ _ hs
      refine (Ok.need hs).bind fun _ e => ?_
      subst e
      refine (g.useIn hw.1 hc.1).bind fun x hx => (Ok.need hp).bind fun _ e => ?_
      subst e
      have h := state_read (n := x.1) g.world g.places hs hp (known_state hm hs).2.1
      simp only [hx.2, ite_true]
      refine g.putRow (h.1 ▸ hw.2) ?_ fun j v hv => ?_
      · rw [h.1]
        cases hn : types.size with
        | zero => exact absurd hn (Nat.pos_iff_ne_zero.mp (known_state hm hs).2.2)
        | succ n =>
          obtain ⟨_, ht, _⟩ := span_each hc.2 n (by omega)
          have := reg_lt ht
          omega
      · obtain ⟨type, ht, hv'⟩ := h.2 j v hv
        obtain ⟨type', ht', h'⟩ := span_each hc.2 j (h.1 ▸ (Array.getElem?_eq_some_iff.mp hv).1)
        rw [ht] at h'; cases h'
        exact ⟨type, ht', hv'⟩
    · cases hc
  case SetS =>
    obtain ⟨⟨_, _⟩, hc⟩ := hc
    split at hc
    · next state types hs =>
      simp only [hs, leads_if, leads_one] at hw
      simp only [Bool.and_eq_true] at hc
      obtain ⟨p, old, j, hp, hold, hsame⟩ := g.places _ _ _ hs
      refine (Ok.need hs).bind fun _ e => ?_
      subst e
      refine (g.useIn hw.1.1 hc.1).bind fun x hx => (Ok.need hp).bind fun _ e => ?_
      subst e
      refine (g.span hc.2 (all_true hw.1.2)).bind fun new hnew => ?_
      have h := state_read (n := x.1) g.world g.places hs hp (known_state hm hs).2.1
      obtain ⟨good, gr⟩ := setState_good (n := x.1) g.world (state_write g.places hs hp h) (state_write g.places hs hp hnew)
      simp only [hx.2, ite_true]
      exact (g.grow gr good).next hw.2
    · cases hc
  case AddS =>
    obtain ⟨⟨_, number⟩, hc⟩ := hc
    split at hc
    · next state types hs =>
      simp only [hs, leads_if, leads_one] at hw
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨⟨one, kind⟩, hspan⟩ := hc
      obtain ⟨p, old, j, hp, hold, hsame⟩ := g.places _ _ _ hs
      refine (Ok.need hs).bind fun _ e => ?_
      subst e
      refine (g.useIn hw.1.1 kind).bind fun x hx => (Ok.need hp).bind fun q e => ?_
      subst e
      obtain ⟨type, ha, hty⟩ := span_each hspan 0 (by omega)
      have number : type = .int ∨ type = .num := by
        rcases number with h | h <;> (rw [show m.reg s.func i.a.toNat = _ from ha] at h; cases h; simp)
      refine (g.get (all_true hw.1.2 0 (by omega)) ha).bind fun v hv => ?_
      have h := state_read (n := x.1) g.world g.places hs hp (known_state hm hs).2.1
      have h0 := Array.getElem?_eq_getElem (show 0 < (m.held s.world x.1 q types).size by rw [h.1]; omega)
      obtain ⟨type', hty', ho⟩ := h.2 0 _ h0
      rw [hty] at hty'; cases hty'
      simp only [hx.2, ite_true, h0]
      refine (sum_ok ho hv number).bind fun new hnew => ?_
      have hnew : Results m s.world types #[new] := ⟨by simp [one], fun j v hv => by
        cases j with
        | zero => cases hv; exact ⟨type, hty, hnew⟩
        | succ j => simp at hv⟩
      obtain ⟨good, gr⟩ := setState_good (n := x.1) g.world (state_write g.places hs hp h) (state_write g.places hs hp hnew)
      exact (g.grow gr good).next hw.2
    · cases hc
  case KeyS =>
    obtain ⟨_, hc⟩ := hc
    split at hc
    · next k hb =>
      obtain ⟨type, hkey, ha⟩ := is_some hc
      obtain ⟨t, hkey, hty⟩ := Option.bind_eq_some_iff.mp hkey
      obtain ⟨kind, hkind, hkey⟩ := Option.bind_eq_some_iff.mp hkey
      refine (g.scope hw.1 hb).bind fun n hn => (g.use hn).bind fun x hx => ?_
      obtain ⟨rest, e, _⟩ := path_kind hkind hx.2
      obtain ⟨hsize, hall, _⟩ := g.world.scopes n x hx.1 _ _ _ e
      have hlt : i.at < x.key.size := by rw [hsize, Array.size_map]; exact (Array.getElem?_eq_some_iff.mp hkey).1
      have hv := Array.getElem?_eq_getElem hlt
      refine (Ok.need hv).bind fun _ e => ?_
      subst e
      obtain ⟨type', ht, hp⟩ := hall _ _ hv
      rw [Array.getElem?_map, hkey, Option.map_some, hty] at ht; cases ht
      exact g.put hw.2 ha hp.has
    · cases hc
  case Outer =>
    split at hc
    · next k hb =>
      cases hkind : m.kind? k.toNat with
      | none => simp [hkind] at hc
      | some kind =>
      simp only [hkind, Option.any_some] at hc
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      refine (g.scope hw.1 hb).bind fun n hn => (g.use hn).bind fun x hx => ?_
      obtain ⟨rest, e, hp⟩ := path_kind hkind hx.2
      obtain ⟨_, _, y, hy, e⟩ := g.world.scopes n x hx.1 _ _ _ e
      exact g.put hw.2 hc.2 (.scope hy (e ▸ hp))
    · cases hc
  case Current =>
    obtain ⟨⟨_, h16⟩, hc⟩ := hc
    split at hc
    · next kind hkind =>
      simp only [hkind, leads_if, leads_one] at hw
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨path, hp⟩ := path_some (tables_good hm) i.at (.inr (by rw [hkind]; rfl))
      have h16 : i.at.toUInt16.toNat = i.at := by simp [Nat.toUInt16, Nat.mod_eq_of_lt h16]
      refine (Ok.need hkind).bind fun _ e => ?_
      subst e
      refine (Ok.need hp).bind fun _ e => ?_
      subst e
      refine (g.useIn hw.1 hc.1.1).bind fun x _ => g.putRow hw.2 (reg_lt hc.2) fun j v hv => ?_
      match j with
      | 0 => cases hv; exact ⟨_, hc.1.2, .bool⟩
      | 1 =>
        cases hv
        refine ⟨_, hc.2, ?_⟩
        cases hf : (s.world.current x.1 _).bind _ with
        | none => exact .noScope
        | some k =>
          obtain ⟨k', _, hf⟩ := Option.bind_eq_some_iff.mp hf
          split at hf
          · next y hy =>
            split at hf
            · next e => cases hf; exact .scope hy (by rw [h16, hp, e])
            · cases hf
          · cases hf
      | j + 2 => simp at hv
    · cases hc
  case Close =>
    obtain ⟨hc, _⟩ := hc
    split at hc
    · next k ha =>
      refine (g.scope hw.1 ha).bind fun n hn => (g.use hn).bind fun x hx => ⟨?_, x, hx.1, ?_⟩
      · exact Fine.goOn (s := { s with pc := s.pc + 1 }) ⟨g.func, g.regs, g.stack, g.world, g.places, g.grows⟩ hw.2
      · obtain ⟨_, _, ht⟩ := reg_some ha
        obtain ⟨kind, hkind⟩ := Option.isSome_iff_exists.mp (types_good hm ht)
        obtain ⟨rest, e, _⟩ := path_kind hkind hx.2
        rw [e]; simp
    · cases hc
  case Undo =>
    exact ⟨Fine.goOn (s := { s with pc := s.pc + 1 }) ⟨g.func, g.regs, g.stack, g.world, g.places, g.grows⟩ hw, trivial⟩
  case Quit => trivial
  case Ask | Together =>
    obtain ⟨⟨_, hc⟩, _⟩ := hc
    split at hc
    · next row hr =>
      simp only [hr, leads_if, leads_one] at hw
      simp only [Bool.and_eq_true] at hc
      refine Ok.useSteps fun n => (Ok.need hr).bind fun _ e => ?_
      subst e
      refine ((g.steps n).spanRow hc.2 (all_true hw.1)).bind fun inputs h => ?_
      exact ⟨⟨st, hknown, g.steps n⟩, i, _, hi, hop, rfl, hr, h⟩
    · cases hc
  case Tell =>
    refine Ok.useSteps fun n => ?_
    have g' : Good m last { s with steps := n } := ⟨st, hknown, g.steps n⟩
    obtain ⟨tell, told, ht, e, _⟩ := told_good hm g' hi hop
    rw [e]
    have hr : m.row i = some { results := #[], inputs := (tell.inputs.filter (·.given.isNone)).map (m.ty ·.type) } := by
      simp only [Module.row, hop, ht, Option.map_some]
    obtain ⟨s', ha⟩ : ∃ s', State.answer m { s with steps := n } #[] = some s' := by simp [State.answer, hi, hr]
    show Ok m last (need (State.answer m { s with steps := n } #[])) _
    rw [ha]
    refine answer_good g' ha fun i' row' h1 h2 => ?_
    cases hi.symm.trans h1
    cases hr.symm.trans h2
    exact ⟨rfl, fun j v hv => by simp at hv⟩
  case Single =>
    obtain ⟨⟨_, hc⟩, _⟩ := hc
    split at hc
    · next row hr =>
      simp only [hr, leads_if, leads_one] at hw
      simp only [Bool.and_eq_true] at hc
      refine Ok.useSteps fun n => (Ok.need hr).bind fun _ e => ?_
      subst e
      have hr' := hr
      simp only [Module.row, hop, Option.map_eq_some_iff] at hr'
      obtain ⟨f, hf, e⟩ := hr'
      refine (Ok.need hf).bind fun _ e => ?_
      subst e
      refine ((g.steps n).spanRow hc.2 (all_true hw.1)).bind fun inputs h => ?_
      have asks : EndGood m last (.rest (.asks .Single i.at inputs) { s with steps := n }) :=
        ⟨⟨st, hknown, g.steps n⟩, i, _, hi, hop, rfl, hr, h⟩
      split
      · exact asks
      · next h0 =>
        obtain ⟨h1, k, h2⟩ := func_inside (startFunc_good hm hf) (by simpa using h0)
        rw [← e] at h
        have hsize := h.1
        have hle := (func_regs (startFunc_good hm hf)).2
        simp only [Func.takes, Array.size_map, Array.size_extract] at hsize
        obtain ⟨type, ht, hv⟩ := h.2 0 _ (Array.getElem?_eq_getElem (by omega))
        obtain ⟨t, h3, h4⟩ := reg_some h2
        simp only [Func.takes, Array.getElem?_map, Array.getElem?_extract] at ht
        rw [ite_eq_left (by omega), Nat.zero_add, h3, Option.map_some, h4] at ht
        cases ht
        rw [Array.getElem?_eq_getElem (by omega)]
        generalize inputs[0] = v at hv
        cases hv with
        | noScope => exact ((g.steps n).use (Has.noScope (k := 0))).bind fun _ _ => asks
        | scope h2 h3 => exact ((g.steps n).use (.scope h2 h3)).bind fun _ _ => asks
    · cases hc
  case Open | Forget =>
    obtain ⟨⟨_, hc⟩, _⟩ := hc
    split at hc
    · next row hr =>
      simp only [hr, leads_if, leads_one] at hw
      simp only [Bool.and_eq_true] at hc
      refine Ok.useSteps fun n => (Ok.need hr).bind fun _ e => ?_
      subst e
      have hr' := hr
      simp only [Module.row, hop, Option.map_eq_some_iff] at hr'
      obtain ⟨kind, hkind, e⟩ := hr'
      refine (Ok.need hkind).bind fun _ e => ?_
      subst e
      refine ((g.steps n).spanRow hc.2 (all_true hw.1)).bind fun inputs h => ?_
      have asks : EndGood m last (.rest (.asks _ i.at inputs) { s with steps := n }) :=
        ⟨⟨st, hknown, g.steps n⟩, i, _, hi, hop, rfl, hr, h⟩
      split
      · exact asks
      · next h0 =>
        have h1 : 0 < inputs.size := by
          rw [h.1, ← e]; simp [Kind.outside, h0]; omega
        obtain ⟨type, ht, hv⟩ := h.2 0 _ (Array.getElem?_eq_getElem h1)
        rw [← e] at ht
        simp only [Kind.outside, beq_iff_eq, h0, ite_false, List.getElem?_toArray, Array.getElem?_append, List.size_toArray,
          List.length_cons, List.length_nil, Nat.zero_lt_succ, ite_true, Nat.zero_add, List.getElem?_cons_zero,
          Option.some.injEq] at ht
        subst ht
        rw [Array.getElem?_eq_getElem h1]
        generalize inputs[0] = v at hv
        cases hv with
        | noScope => exact ((g.steps n).use (Has.noScope (k := 0))).bind fun _ _ => asks
        | scope h2 h3 => exact ((g.steps n).use (.scope h2 h3)).bind fun _ _ => asks
    · cases hc

/-! ## A whole run -/

/-- The state after `n` steps, if it hasn't ended. -/
def Module.after (m : Module) (s : State) : Nat → Run State
  | 0 => .ok s
  | n + 1 => m.step s >>= (m.after · n)

/-- A new task with inputs of the right types is good. -/
theorem begin_good (hf : m.checkFunc f = true) (hw : WorldGood w) (hp : PlacesGood m w places)
    (h : Fit m w (f.takes m) inputs) : Good m ⟨f.results, w⟩ (f.begin inputs steps w places) := by
  have hsize : inputs.size = f.inputs.toNat := by
    have := (func_regs hf).2
    rw [h.1]; simp only [Func.takes, Array.size_map, Array.size_extract]; omega
  refine Fine.goOn (st := f.entry) ⟨hf, ⟨?_, fun j type v hj ht hv => ?_⟩, rfl, hw, hp, Grows.rfl⟩ (func_entry hf)
  · have := (func_regs hf).2
    simp only [Func.begin, fill, Array.size_append, Array.size_replicate]; omega
  · dsimp only [Func.begin] at ht hv
    by_cases h1 : j < f.inputs.toNat
    · simp only [fill, Array.getElem?_append, hsize, h1, ite_true] at hv
      obtain ⟨type', hty, h⟩ := h.2 j v hv
      obtain ⟨t, ht', hty'⟩ := reg_some ht
      simp only [Func.takes, Array.getElem?_map, Array.getElem?_extract] at hty
      split at hty
      · rw [Nat.zero_add, ht', Option.map_some, hty'] at hty; cases hty; exact h
      · cases hty
    · exact absurd (by
        simp only [stateOf, Func.entry, Array.getD_eq_getD_getElem?, Array.getElem?_mapIdx]
        cases f.regs[j]? <;> simp [h1]) hj

theorem no_inputs (h0 : f.inputs = 0) : Fit m w (f.takes m) #[] :=
  ⟨by simp [Func.takes, h0], fun j v hv => by simp at hv⟩

theorem start_good (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) (h0 : f.inputs = 0) :
    Good m ⟨f.results, (World.load {} m).1⟩ (m.start f steps) :=
  have ⟨h1, _, h2⟩ := load_good hm new_good
  begin_good (func_good hm h) h1 h2 (no_inputs h0)

/-- What others did in between leaves it good, at any instruction. -/
theorem Good.grow (g : Good m last s) (gr : Grows s.world w) (hw : WorldGood w) :
    Good m ⟨last.results, w⟩ { s with world := w } := by
  obtain ⟨st, hk, g⟩ := g
  have g := g.grow gr hw
  refine ⟨st, hk, g.func, g.regs, ?_, g.world, g.places, Grows.rfl⟩
  have : ∀ {stack results}, StackGood m w last results stack → StackGood m w ⟨last.results, w⟩ results stack := by
    intro stack
    induction stack with
    | nil => exact id
    | cons f rest ih => exact fun ⟨h1, h2, h3, h4, h5⟩ => ⟨h1, h2, h3, h4, ih h5⟩
  exact this g.stack

theorem Asking.grow (h : Asking m s what) (gr : Grows s.world w) : Asking m { s with world := w } what := by
  cases what with
  | asks op k inputs =>
    obtain ⟨i, row, h1, h2, h3, h4, h5⟩ := h
    exact ⟨i, row, h1, h2, h3, h4, h5.grow gr⟩
  | close n =>
    obtain ⟨x, hx, h⟩ := h
    obtain ⟨x', hx', e⟩ := gr.scopes _ _ hx
    exact ⟨x', hx', e ▸ h⟩
  | undo => trivial

/-- However many steps a checked module takes, the state is good, or it ended in a good way. -/
theorem after_good (hm : m.check = true) (g : Good m last s) (n : Nat) : Ok m last (m.after s n) (Good m last) := by
  induction n generalizing s with
  | zero => exact g
  | succ n ih => exact (step_good hm g).bind fun _ g' => ih g'

/-- At each moment of a run the check knows the states of the registers, and one that it says is set holds a value of its type. -/
theorem set_holds (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) (h0 : f.inputs = 0)
    (ha : m.after (m.start f steps) n = .ok s) :
    ∃ st, (m.known s.func)[s.pc]? = some (some st) ∧ ∀ r type, isSet st r = true → m.reg s.func r = some type →
      ∃ v, s.regs[r]? = some v ∧ Has m s.world v type := by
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
    (hr : m.run (m.start f steps) = some (.done results w)) : Results m w f.results results :=
  (run_good hm (start_good hm h h0) hr).2.2

end Drip
