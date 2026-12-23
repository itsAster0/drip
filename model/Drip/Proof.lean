import Drip.Run

/-! A module that passes the check never reaches `End.wrong`, and each register always holds a value of its type.

`Good` is what stays true. `step_good` says that one step keeps it, and `run_good` that the end is good as well. -/

namespace Drip

variable {m : Module} {last : Option UInt16} {s : State} {f : Func}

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

/-- Registers, or the fields of a row: as many as there are types, and each of its type. -/
def Slots (m : Module) (rows : Array Row) (types : Array UInt16) (values : Array Value) : Prop :=
  types.size = values.size ∧
  ∀ (j : Nat) t type v, types[j]? = some t → m.ty t = some type → values[j]? = some v → Has m rows v type

def RowsGood (m : Module) (rows : Array Row) : Prop :=
  ∀ (n : Nat) (row : Row), rows[n]? = some row →
    ∃ types, m.records[row.record.toNat]? = some types ∧ Slots m rows types row.fields

/-- The functions that wait. `result` is that of the function above them, and `last` that of function 0. -/
def StackGood (m : Module) (rows : Array Row) (last : Option UInt16) : Option UInt16 → List Frame → Prop
  | result, [] => result = last
  | result, f :: rest =>
    m.checkFunc f.func = true ∧ f.pc + 1 < f.func.code.size ∧ Slots m rows f.func.regs f.regs ∧
    (∀ t, result = some t → ∃ type, m.ty t = some type ∧ m.reg f.func f.a.toNat = some type) ∧
    StackGood m rows last f.func.result rest

structure Good (m : Module) (last : Option UInt16) (s : State) : Prop where
  func : m.checkFunc s.func = true
  pc : s.pc < s.func.code.size
  regs : Slots m s.rows s.func.regs s.regs
  stack : StackGood m s.rows last s.func.result s.stack
  rows : RowsGood m s.rows

/-- Never `wrong`, and a result has the type that function 0 promised. -/
def EndGood (m : Module) (last : Option UInt16) : End → Prop
  | .wrong => False
  | .bug _ => True
  | .done none _ => last = none
  | .done (some v) rows => ∃ t type, last = some t ∧ m.ty t = some type ∧ Has m rows v type

/-- Either `P` holds for the result, or it ends in a good way. -/
def Ok (m : Module) (last : Option UInt16) (x : Run α) (P : α → Prop) : Prop :=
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

theorem Slots.grow (g : Grows rows rows') (h : Slots m rows types values) : Slots m rows' types values :=
  ⟨h.1, fun j t type v ht hty hv => (h.2 j t type v ht hty hv).grow g⟩

theorem StackGood.grow (g : Grows rows rows') :
    ∀ {result stack}, StackGood m rows last result stack → StackGood m rows' last result stack
  | _, [], h => h
  | _, _ :: _, ⟨hf, hpc, hs, hr, rest⟩ => ⟨hf, hpc, hs.grow g, hr, StackGood.grow g rest⟩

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

theorem Slots.get (h : Slots m rows f.regs values) (hr : m.reg f r = some type) :
    ∃ v, values[r]? = some v ∧ Has m rows v type := by
  obtain ⟨t, ht, hty⟩ := reg_some hr
  have hlt : r < values.size := h.1 ▸ (Array.getElem?_eq_some_iff.mp ht).1
  exact ⟨values[r], Array.getElem?_eq_getElem hlt, h.2 r t type _ ht hty (Array.getElem?_eq_getElem hlt)⟩

theorem Slots.set (h : Slots m rows types values)
    (hv : ∀ t type, types[r]? = some t → m.ty t = some type → Has m rows v type) :
    Slots m rows types (values.setIfInBounds r v) := by
  refine ⟨by simpa using h.1, fun j t type w ht hty hw => ?_⟩
  rw [Array.getElem?_setIfInBounds] at hw
  split at hw
  · next e =>
    subst e
    split at hw
    · cases hw; exact hv t type ht hty
    · cases hw
  · exact h.2 j t type w ht hty hw

namespace Good

theorem get (g : Good m last s) (h : m.reg s.func r.toNat = some type) :
    Ok m last (s.get r) fun v => Has m s.rows v type := by
  obtain ⟨v, hv, ht⟩ := g.regs.get h
  simpa [State.get, hv, Ok] using ht

theorem int (g : Good m last s) (h : m.reg s.func r.toNat = some .int) :
    Ok m last (s.int r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get h
  cases ht; simp [State.int, hv, Ok]

theorem num (g : Good m last s) (h : m.reg s.func r.toNat = some .num) :
    Ok m last (s.num r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get h
  cases ht; simp [State.num, hv, Ok]

theorem bool (g : Good m last s) (h : m.reg s.func r.toNat = some .bool) :
    Ok m last (s.bool r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get h
  cases ht; simp [State.bool, hv, Ok]

theorem text (g : Good m last s) (h : m.reg s.func r.toNat = some .text) :
    Ok m last (s.text r) fun _ => True := by
  obtain ⟨v, hv, ht⟩ := g.regs.get h
  cases ht; simp [State.text, hv, Ok]

theorem record (g : Good m last s) (h : m.reg s.func r.toNat = some (.record k)) :
    Ok m last (s.record r) fun row => Has m s.rows (.record row) (.record k) := by
  obtain ⟨v, hv, ht⟩ := g.regs.get h
  cases ht <;> simp only [State.record, hv, Ok]
  · exact .zeroRow
  · next h e => exact .row h e

theorem list (g : Good m last s) (h : m.reg s.func r.toNat = some (.list t)) :
    Ok m last (s.list r) fun xs => Has m s.rows (.list xs) (.list t) := by
  obtain ⟨v, hv, ht⟩ := g.regs.get h
  cases ht; next h => simpa only [State.list, hv, Ok] using .list h

theorem map (g : Good m last s) (h : m.reg s.func r.toNat = some (.map k v)) :
    Ok m last (s.map r) fun xs => Has m s.rows (.map xs) (.map k v) := by
  obtain ⟨v, hv, ht⟩ := g.regs.get h
  cases ht; next hk hv' => simpa only [State.map, hv, Ok] using .map hk hv'

theorem key (g : Good m last s) (h : m.reg s.func r.toNat = some type) (hk : type.isKey = true) :
    Ok m last (s.key r) fun k => Has m s.rows k.value type := by
  obtain ⟨v, hv, ht⟩ := g.regs.get h
  cases ht <;> simp [Ty.isKey] at hk <;> simp [State.key, hv, Ok, Value.key?, Key.value] <;> constructor

theorem pair (g : Good m last s) (hb : m.reg s.func b.toNat = some .int ∨ m.reg s.func b.toNat = some .bool)
    (hc : m.reg s.func b.toNat = m.reg s.func c.toNat) : Ok m last (s.pair b c) fun _ => True := by
  rcases hb with hb | hb <;>
  · obtain ⟨v, hv, ht⟩ := g.regs.get hb
    obtain ⟨w, hw, hu⟩ := g.regs.get (hc ▸ hb)
    cases ht; cases hu; simp [State.pair, hv, hw, Ok]

theorem span (g : Good m last s) (h : m.checkSpan s.func b types count = true) :
    Ok m last (s.span b count) fun xs => xs.size = count ∧ ∀ (j : Nat) v, xs[j]? = some v →
      ∃ type, types[j]?.bind m.ty = some type ∧ Has m s.rows v type := by
  have each : ∀ j, j < count → ∃ type, m.reg s.func (b.toNat + j) = some type ∧
      types[j]?.bind m.ty = some type := by
    intro j hj
    have h := all_true h j hj
    simp only [Bool.and_eq_true, beq_iff_eq] at h
    obtain ⟨h1, h2⟩ := h
    obtain ⟨type, ht⟩ := Option.isSome_iff_exists.mp h1
    exact ⟨type, ht, h2 ▸ ht⟩
  have size : (s.regs.extract b.toNat (b.toNat + count)).size = count := by
    rw [Array.size_extract]
    cases count with
    | zero => omega
    | succ n =>
      obtain ⟨_, ht, _⟩ := each n (Nat.lt_succ_self n)
      obtain ⟨_, hv, _⟩ := g.regs.get ht
      have := (Array.getElem?_eq_some_iff.mp hv).1
      omega
  simp only [State.span, size, ite_true, Ok]
  refine ⟨trivial, fun j v hv => ?_⟩
  have hj : j < count := size ▸ (Array.getElem?_eq_some_iff.mp hv).1
  obtain ⟨type, ht, hty⟩ := each j hj
  obtain ⟨w, hw, h⟩ := g.regs.get ht
  rw [Array.getElem?_extract] at hv
  split at hv
  · rw [hw] at hv; cases hv; exact ⟨type, hty, h⟩
  · cases hv

/-! ## Going on -/

theorem next (g : Good m last s) (hpc : s.pc + 1 < s.func.code.size) : Ok m last s.next (Good m last) :=
  ⟨g.func, hpc, g.regs, g.stack, g.rows⟩

theorem jump (g : Good m last s) (hk : i.at < s.func.code.size) : Ok m last (s.jump i) (Good m last) :=
  ⟨g.func, hk, g.regs, g.stack, g.rows⟩

theorem put (g : Good m last s) (hpc : s.pc + 1 < s.func.code.size) (h : m.reg s.func a.toNat = some type)
    (hv : Has m s.rows v type) :
    Ok m last (s.put a v) fun s' => Good m last s' ∧ s'.func = s.func := by
  obtain ⟨w, hw, _⟩ := g.regs.get h
  have hlt := (Array.getElem?_eq_some_iff.mp hw).1
  simp only [State.put, hlt, ite_true, Ok]
  refine ⟨⟨g.func, hpc, g.regs.set fun t type' ht hty => ?_, g.stack, g.rows⟩, trivial⟩
  obtain ⟨t', ht', hty'⟩ := reg_some h
  rw [ht] at ht'; cases ht'; rw [hty] at hty'; cases hty'; exact hv

theorem useStep (g : Good m last s) :
    Ok m last s.useStep fun s' => Good m last s' ∧ s'.func = s.func ∧ s'.pc = s.pc := by
  unfold State.useStep
  split
  · trivial
  · exact ⟨⟨g.func, g.pc, g.regs, g.stack, g.rows⟩, rfl, rfl⟩

theorem leave (g : Good m last s)
    (h : match result with
      | none => s.func.result = none
      | some v => ∃ t type, s.func.result = some t ∧ m.ty t = some type ∧ Has m s.rows v type) :
    Ok m last (s.leave result) (Good m last) := by
  have hs := g.stack
  unfold State.leave
  split
  · next e =>
    rw [e] at hs
    cases result <;> simpa [Ok, EndGood, StackGood, ← show _ = last from hs] using h
  · next f rest e =>
    rw [e] at hs
    obtain ⟨hf, hpc, hr, ht, hrest⟩ := hs
    have g' : Good m last { s with func := f.func, pc := f.pc, regs := f.regs, stack := rest, depth := s.depth - 1 } :=
      ⟨hf, Nat.lt_of_succ_lt hpc, hr, hrest, g.rows⟩
    cases result with
    | none => exact g'.next hpc
    | some v =>
      obtain ⟨t, type, hres, hty, hv⟩ := h
      obtain ⟨type', hty', hreg⟩ := ht t hres
      rw [hty] at hty'; cases hty'
      have := g'.put hpc hreg hv
      revert this
      dsimp only
      cases State.put _ f.a v with
      | ok => exact And.left
      | error => exact id

end Good

theorem Ok.left {x : Run α} {P Q : α → Prop} (h : Ok m last x fun a => P a ∧ Q a) : Ok m last x P := by
  cases x with
  | ok a => exact h.1
  | error e => exact h

theorem clear_put {a : UInt8} : (s.clear a).put a v = s.put a v := by
  simp [State.clear, State.put]

/-! ## What the check says -/

theorem type_there {a : Option Ty} (h : a.isSome = true) : ∃ type, a = some type := Option.isSome_iff_exists.mp h

theorem types_good (hm : m.check = true) {t : UInt16} (h : m.ty t = some type) :
    m.checkType t.toNat type = true := by
  simp only [Module.check, Bool.and_eq_true] at hm
  obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
  exact e ▸ all_true hm.1.1 _ hlt

theorem func_good (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) : m.checkFunc f = true := by
  simp only [Module.check, Bool.and_eq_true, Array.all_eq_true] at hm
  obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
  exact e ▸ hm.2 k hlt

theorem func_size (h : m.checkFunc f = true) : 0 < f.code.size := by
  simp only [Module.checkFunc, Bool.and_eq_true, decide_eq_true_eq] at h
  exact h.1.2

theorem func_ins (h : m.checkFunc f = true) (hi : f.code[pc]? = some i) : m.checkIns f pc i = true := by
  simp only [Module.checkFunc, Bool.and_eq_true] at h
  obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp hi
  exact e ▸ all_true h.2 pc hlt

theorem key_type (hm : m.check = true) {t : UInt16} (h : m.ty t = some (.map k v)) (hk : m.ty k = some type) :
    type.isKey = true := by
  have := types_good hm h
  simp only [Module.checkType, Bool.and_eq_true, hk, Option.any_some] at this
  exact this.2

theorem zero_has {t : UInt16} (h : m.ty t = some type) : Has m rows (m.zero t) type := by
  simp only [Module.zero, h, Option.map_some, Option.getD_some]
  cases type <;> simp only [Ty.zero] <;> constructor <;> simp

theorem start_slots {types : Array UInt16} : Slots m rows types (types.map m.zero) := by
  refine ⟨by simp, fun j t type v ht hty hv => ?_⟩
  simp only [Array.getElem?_map, ht, Option.map_some, Option.some.injEq] at hv
  exact hv ▸ zero_has hty

/-! ## One step -/

/-- `put` as the last thing that an instruction does. -/
theorem Good.put' (g : Good m last s) (hpc : s.pc + 1 < s.func.code.size) (h : m.reg s.func a.toNat = some type)
    (hv : Has m s.rows v type) : Ok m last (s.put a v) (Good m last) := (g.put hpc h hv).left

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

/-- What `New` does to the rows. -/
theorem Good.push (g : Good m last s) {r : UInt16} {types : Array UInt16} (hr : m.records[r.toNat]? = some types)
    (hf : Slots m s.rows types fields) :
    Good m last { s with rows := s.rows.push { record := r, fields } } := by
  refine ⟨g.func, g.pc, g.regs.grow GrowsPush, g.stack.grow GrowsPush, fun n row h => ?_⟩
  dsimp only at h
  rw [Array.getElem?_push] at h
  split at h
  · cases h; exact ⟨types, hr, hf.grow GrowsPush⟩
  · obtain ⟨types', hr', hf'⟩ := g.rows n row h
    exact ⟨types', hr', hf'.grow GrowsPush⟩

/-- What `SetF` does to the rows. -/
theorem Good.setField (g : Good m last s) {r : UInt16} {n k : Nat}
    (hrow : ∃ row, s.rows[n]? = some row ∧ row.record = r)
    (hv : ∀ types t type, m.records[r.toNat]? = some types → types[k]? = some t → m.ty t = some type →
      Has m s.rows v type) :
    Good m last { s with rows := s.rows.modify n fun row => { row with fields := row.fields.setIfInBounds k v } } := by
  have grows : Grows s.rows (s.rows.modify n fun row => { row with fields := row.fields.setIfInBounds k v }) := by
    intro j row h
    by_cases e : n = j
    · exact ⟨{ row with fields := row.fields.setIfInBounds k v }, by simp [Array.getElem?_modify, e, h], rfl⟩
    · exact ⟨row, by simp [Array.getElem?_modify, e, h], rfl⟩
  refine ⟨g.func, g.pc, g.regs.grow grows, g.stack.grow grows, fun j row h => ?_⟩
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

theorem record_of {a : UInt8} {r : UInt16} {types : Array UInt16} (h : m.reg f a.toNat = some (.record r))
    (hr : m.records[r.toNat]? = some types) : m.recordOf f a = some (r, types) := by
  simp [Module.recordOf, h, hr]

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

/-- One step from a good state is a good state or a good end. -/
theorem step_good (hm : m.check = true) (g : Good m last s) : Ok m last (m.step s) (Good m last) := by
  obtain ⟨i, hi⟩ : ∃ i, s.func.code[s.pc]? = some i := ⟨_, Array.getElem?_eq_getElem g.pc⟩
  have hc := func_ins g.func hi
  unfold Module.step
  simp only [hi]
  simp only [Module.checkIns, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq] at hc
  obtain ⟨hpc, hc⟩ := hc
  cases hop : i.op <;> simp only [hop] at hc hpc ⊢ <;>
    simp only [Op.ends, Bool.false_eq_true, or_false, or_true, Bool.and_eq_true, Bool.or_eq_true, beq_iff_eq,
      decide_eq_true_eq] at hc hpc
  case Int => exact g.put' hpc hc .int
  case IntK => exact (Ok.need (Array.getElem?_eq_getElem hc.2)).bind fun _ _ => g.put' hpc hc.1.1 .int
  case Num => exact (Ok.need (Array.getElem?_eq_getElem hc.2)).bind fun _ _ => g.put' hpc hc.1.1 .num
  case Bool => exact g.put' hpc hc.1 .bool
  case Text => exact (Ok.need (Array.getElem?_eq_getElem hc.2)).bind fun _ _ => g.put' hpc hc.1.1 .text
  case Move =>
    obtain ⟨type, ht⟩ := type_there hc.1
    exact (g.get (hc.2 ▸ ht)).bind fun _ hv => g.put' hpc ht hv
  case AddI | SubI | MulI =>
    exact (g.int hc.1.2).bind fun _ _ => (g.int hc.2).bind fun _ _ => Ok.whole.bind fun _ _ => g.put' hpc hc.1.1 .int
  case DivI | RemI =>
    refine (g.int hc.1.2).bind fun _ _ => (g.int hc.2).bind fun _ _ => ?_
    split
    · trivial
    · exact Ok.whole.bind fun _ _ => g.put' hpc hc.1.1 .int
  case AddIK | MulIK => exact (g.int hc.2).bind fun _ _ => Ok.whole.bind fun _ _ => g.put' hpc hc.1 .int
  case RemIK => exact (g.int hc.1.2).bind fun _ _ => Ok.whole.bind fun _ _ => g.put' hpc hc.1.1 .int
  case AddN | SubN | MulN | DivN =>
    exact (g.num hc.1.2).bind fun _ _ => (g.num hc.2).bind fun _ _ => g.put' hpc hc.1.1 .num
  case ToNum => exact (g.int hc.2).bind fun _ _ => g.put' hpc hc.1 .num
  case Floor => exact (g.num hc.2).bind fun _ _ => Ok.floor.bind fun _ _ => g.put' hpc hc.1 .int
  case ScaleN => exact (g.int hc.1.2).bind fun _ _ => (g.num hc.2).bind fun _ _ => g.put' hpc hc.1.1 .num
  case MulAddN =>
    exact (g.num hc.1.1).bind fun _ _ => (g.num hc.1.2).bind fun _ _ => (g.num hc.2).bind fun _ _ =>
      g.put' hpc hc.1.1 .num
  case EqI => exact (g.pair hc.1.2 hc.2).bind fun _ _ => g.put' hpc hc.1.1 .bool
  case LtI | LeI =>
    exact (g.int hc.1.2).bind fun _ _ => (g.int hc.2).bind fun _ _ => g.put' hpc hc.1.1 .bool
  case EqN | LtN | LeN =>
    exact (g.num hc.1.2).bind fun _ _ => (g.num hc.2).bind fun _ _ => g.put' hpc hc.1.1 .bool
  case EqT => exact (g.text hc.1.2).bind fun _ _ => (g.text hc.2).bind fun _ _ => g.put' hpc hc.1.1 .bool
  case EqR =>
    obtain ⟨⟨ha, hb⟩, hbc⟩ := hc
    split at hb
    · next hb' =>
      exact (g.record hb').bind fun _ _ => (g.record (hbc ▸ hb')).bind fun _ _ => g.put' hpc ha .bool
    · cases hb
  case Not => exact (g.bool hc.2).bind fun _ _ => g.put' hpc hc.1 .bool
  case Jump => exact g.jump hc.2
  case Back => exact g.useStep.bind fun _ ⟨g', hf, _⟩ => g'.jump (hf ▸ Nat.lt_of_le_of_lt hc.2 g.pc)
  case JumpIf =>
    refine (g.bool hc.1).bind fun _ _ => ?_
    split
    · exact g.jump hc.2.2
    · exact g.next hpc
  case JumpNot =>
    refine (g.bool hc.1).bind fun _ _ => ?_
    split
    · exact g.next hpc
    · exact g.jump hc.2.2
  case JumpLtI | JumpLeI =>
    refine (g.int hc.1.1).bind fun _ _ => (g.int hc.1.2).bind fun _ _ => ?_
    split
    · exact g.jump hc.2.2
    · exact g.next hpc
  case JumpLtIK =>
    refine (g.int hc.1).bind fun _ _ => ?_
    split
    · exact g.jump hc.2.2
    · exact g.next hpc
  case Loop =>
    refine g.useStep.bind fun s1 ⟨g1, hf1, hp1⟩ => ?_
    rw [← hf1] at hc hpc
    rw [← hp1] at hpc
    refine (g1.int hc.1.1).bind fun _ _ => Ok.whole.bind fun _ _ =>
      (g1.put hpc hc.1.1 .int).bind fun s2 ⟨g2, hf2⟩ => ?_
    refine (g2.int (hf2 ▸ hc.1.2)).bind fun _ _ => ?_
    split
    · exact g2.jump (hf2 ▸ hf1 ▸ Nat.lt_of_le_of_lt hc.2.2 g.pc)
    · exact g2
  case Some =>
    split at hc
    · next t ha =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨type, ht⟩ := type_there hc.1
      refine (g.get ht).bind fun v hv => g.put' hpc ha (.some fun type' ht' => ?_)
      rw [← hc.2, ht] at ht'; cases ht'; exact hv
    · cases hc
  case Nil =>
    split at hc
    · next ha => exact g.put' hpc ha .nil
    · cases hc
  case JumpNil =>
    split at hc
    · next t hb =>
      simp only [Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at hc
      obtain ⟨type, ht⟩ := type_there hc.1.1
      refine (g.get hb).bind fun v hv => ?_
      cases hv with
      | nil => exact g.jump hc.2.2
      | some h => exact g.put' hpc ht (h type (hc.1.2 ▸ ht))
    · cases hc
  case Call =>
    obtain ⟨_, hc⟩ := hc
    split at hc
    · next f hf =>
      simp only [Bool.and_eq_true] at hc
      obtain ⟨hspan, hres⟩ := hc
      refine g.useStep.bind fun s1 ⟨g1, hf1, hp1⟩ => ?_
      split
      · trivial
      · refine (Ok.need hf).bind fun _ e => ?_
        subst e
        refine (g1.span (hf1 ▸ hspan)).bind fun xs ⟨hsize, hxs⟩ => ?_
        have hgood := func_good hm hf
        refine ⟨hgood, func_size hgood, ⟨by simp, fun j t type v ht hty hv => ?_⟩,
          ⟨g1.func, by rw [hf1, hp1]; exact hpc, g1.regs, fun t ht => ?_, g1.stack⟩, g1.rows⟩
        · simp only [Array.getElem?_mapIdx, ht, Option.map_some, Option.some.injEq] at hv
          subst hv
          split
          · next hj =>
            obtain ⟨type', hty', h⟩ := hxs j xs[j] (Array.getElem?_eq_getElem hj)
            simp only [ht, Option.bind_some, hty, Option.some.injEq] at hty'
            subst hty'
            simpa [Array.getD, hj] using h
          · exact zero_has hty
        · dsimp only at ht ⊢
          rw [ht] at hres
          simp only [Bool.and_eq_true, beq_iff_eq] at hres
          obtain ⟨type, h⟩ := type_there hres.1
          exact ⟨type, hres.2 ▸ h, hf1 ▸ h⟩
    · cases hc
  case Ret =>
    split at hc
    · cases hc
    · cases hc
    · next t type hr ha =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      exact (g.get ha).bind fun v hv => g.leave ⟨t, type, hr, hc.1, hv⟩
  case RetNone => exact g.leave (Option.isNone_iff_eq_none.mp hc)
  case Stop => trivial
  case New =>
    split at hc
    · next r ha =>
      obtain ⟨types, hr, hspan⟩ : ∃ types, m.records[r.toNat]? = some types ∧
          m.checkSpan s.func i.b types types.size = true := by
        cases hr : m.records[r.toNat]? with
        | none => simp [hr] at hc
        | some types => exact ⟨types, rfl, by simpa [hr] using hc⟩
      refine (Ok.need (record_of ha hr)).bind fun _ e => ?_
      subst e
      refine (g.span hspan).bind fun xs ⟨hsize, hxs⟩ => ?_
      have g1 := g.push hr (fields := xs) ⟨hsize.symm, fun j t type v ht hty hv => by
        obtain ⟨type', hty', h⟩ := hxs j v hv
        simp only [ht, Option.bind_some, hty, Option.some.injEq] at hty'
        exact hty' ▸ h⟩
      refine g1.put' hpc ha ?_
      simp only [Array.size_push]
      exact .row (row := { record := r, fields := xs }) (by simp) rfl
    · cases hc
  case GetF =>
    split at hc
    · next r hb =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨type, ha⟩ := type_there hc.1.2
      have hfield := hc.2 ▸ ha
      simp only [Option.bind_eq_some_iff] at hfield
      obtain ⟨t, ⟨types, hr, ht⟩, hty⟩ := hfield
      refine (g.record hb).bind fun row hrow => ?_
      cases hrow with
      | zeroRow =>
        refine (Ok.need (record_of hb hr)).bind fun _ e => ?_
        subst e
        refine (Ok.need ht).bind fun _ e => ?_
        subst e
        exact g.put' hpc ha (zero_has hty)
      | @row n row _ hn hrec =>
        obtain ⟨types', hr', hf⟩ := g.rows n row hn
        rw [hrec, hr] at hr'; cases hr'
        have hlt := hf.1 ▸ (Array.getElem?_eq_some_iff.mp ht).1
        have hv := Array.getElem?_eq_getElem hlt
        refine (Ok.need (a := row.fields[i.at]) (by simp [hn, hv])).bind fun _ e => ?_
        subst e
        exact g.put' hpc ha (hf.2 _ t type _ ht hty hv)
    · cases hc
  case SetF =>
    split at hc
    · next r ha =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨type, hb⟩ := type_there hc.1.2
      refine (g.get hb).bind fun v hv => (g.record ha).bind fun row hrow => ?_
      cases hrow with
      | zeroRow => trivial
      | @row n row _ hn hrec =>
        simp only [(Array.getElem?_eq_some_iff.mp hn).1, ite_true]
        refine (g.setField ⟨row, hn, hrec⟩ fun types t type' hr ht hty => ?_).next hpc
        rw [hc.2] at hb
        simp only [hr, Option.bind_some, ht, hty, Option.some.injEq] at hb
        exact hb ▸ hv
    · cases hc
  case NewL =>
    split at hc
    · next ha => exact g.put' hpc ha (.list (by simp))
    · cases hc
  case LenL =>
    obtain ⟨ha, hb⟩ := hc
    split at hb
    · rename m.reg _ _ = some (.list _) => h
      exact (g.list h).bind fun _ _ => Ok.whole.bind fun _ _ => g.put' hpc ha .int
    · cases hb
  case GetL =>
    split at hc
    · next t hb =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨type, ha⟩ := type_there hc.1.1
      refine (g.list hb).bind fun xs hxs => (g.int hc.2).bind fun _ _ => ?_
      split
      · next hn => exact g.put' hpc ha (list_mem hxs (hc.1.2 ▸ ha) _ (getD_mem (inside_lt hn)))
      · trivial
    · cases hc
  case TryL =>
    split at hc
    · next t hb =>
      simp only [Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at hc
      obtain ⟨type, ha⟩ := type_there hc.1.1.1
      refine (g.list hb).bind fun xs hxs => (g.int hc.1.2).bind fun _ _ => ?_
      split
      · next hn => exact g.put' hpc ha (list_mem hxs (hc.1.1.2 ▸ ha) _ (getD_mem (inside_lt hn)))
      · exact g.jump hc.2.2
    · cases hc
  case SetL =>
    split at hc
    · next t ha =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨type, hv⟩ := type_there hc.1.2
      refine (g.int hc.1.1.2).bind fun _ _ => (g.get hv).bind fun v hv' => (g.list ha).bind fun xs hxs => ?_
      split
      · rw [clear_put]
        refine g.put' hpc ha (.list fun type' hty x hx => ?_)
        rcases mem_set hx with h | h
        · exact list_mem hxs hty x h
        · rw [← hc.2, hv] at hty; cases hty; exact h ▸ hv'
      · trivial
    · cases hc
  case Push =>
    split at hc
    · next t ha =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨type, hv⟩ := type_there hc.1.2
      refine (g.get hv).bind fun v hv' => (g.list ha).bind fun xs hxs => ?_
      rw [clear_put]
      refine g.put' hpc ha (.list fun type' hty x hx => ?_)
      rcases Array.mem_push.mp hx with h | h
      · exact list_mem hxs hty x h
      · rw [← hc.2, hv] at hty; cases hty; exact h ▸ hv'
    · cases hc
  case RemoveL =>
    obtain ⟨⟨ha, _⟩, hb⟩ := hc
    split at ha
    · rename m.reg _ _ = some (.list _) => h
      refine (g.int hb).bind fun _ _ => (g.list h).bind fun xs hxs => ?_
      split
      · rw [clear_put]
        exact g.put' hpc h (.list fun type hty x hx => list_mem hxs hty x (mem_erase hx))
      · trivial
    · cases ha
  case NewM =>
    split at hc
    · next ha => exact g.put' hpc ha (.map (by simp) (by simp))
    · cases hc
  case LenM =>
    obtain ⟨ha, hb⟩ := hc
    split at hb
    · rename m.reg _ _ = some (.map _ _) => h
      exact (g.map h).bind fun _ _ => Ok.whole.bind fun _ _ => g.put' hpc ha .int
    · cases hb
  case TryM =>
    split at hc
    · next k v hb =>
      simp only [Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at hc
      obtain ⟨⟨⟨⟨ha, hav⟩, hk⟩, hck⟩, hj⟩ := hc
      obtain ⟨type, ha⟩ := type_there ha
      obtain ⟨key, hk⟩ := type_there hk
      obtain ⟨t, _, ht⟩ := reg_some hb
      refine (g.key hk (key_type hm ht (hck ▸ hk))).bind fun _ _ => (g.map hb).bind fun xs hxs => ?_
      split
      · next hx => exact g.put' hpc ha (map_value hxs (hav ▸ ha) _ (Array.mem_of_find?_eq_some hx))
      · exact g.jump hj.2
    · cases hc
  case SetM =>
    split at hc
    · next k v ha =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨⟨⟨⟨_, hk⟩, hbk⟩, hv⟩, hcv⟩ := hc
      obtain ⟨key, hk⟩ := type_there hk
      obtain ⟨type, hv⟩ := type_there hv
      obtain ⟨t, _, ht⟩ := reg_some ha
      refine (g.key hk (key_type hm ht (hbk ▸ hk))).bind fun k' hk' => (g.get hv).bind fun v' hv' =>
        (g.map ha).bind fun xs hxs => ?_
      have new : ∀ ys : Array (Key × Value), (∀ x ∈ ys, x ∈ xs ∨ x = (k', v')) →
          Has m s.rows (.map ys) (.map k v) := by
        refine fun ys h => .map (fun key' hty x hx => ?_) (fun type' hty x hx => ?_)
        · rcases h x hx with h | h
          · exact map_key hxs hty x h
          · rw [← hbk, hk] at hty; cases hty; exact h ▸ hk'
        · rcases h x hx with h | h
          · exact map_value hxs hty x h
          · rw [← hcv, hv] at hty; cases hty; exact h ▸ hv'
      split
      · rw [clear_put]; exact g.put' hpc ha (new _ fun x hx => mem_set hx)
      · rw [clear_put]; exact g.put' hpc ha (new _ fun x hx => Array.mem_push.mp hx)
    · cases hc
  case RemoveM =>
    split at hc
    · next k v ha =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨key, hk⟩ := type_there hc.1.2
      obtain ⟨t, _, ht⟩ := reg_some ha
      refine (g.key hk (key_type hm ht (hc.2 ▸ hk))).bind fun _ _ => (g.map ha).bind fun xs hxs => ?_
      split
      · rw [clear_put]
        exact g.put' hpc ha (.map (fun type hty x hx => map_key hxs hty x (mem_erase hx))
          (fun type hty x hx => map_value hxs hty x (mem_erase hx)))
      · rw [clear_put]; exact g.put' hpc ha hxs
    · cases hc
  case KeyM =>
    split at hc
    · next k v hb =>
      simp only [Bool.and_eq_true, beq_iff_eq] at hc
      obtain ⟨type, ha⟩ := type_there hc.1.1
      refine (g.map hb).bind fun xs hxs => (g.int hc.2).bind fun _ _ => ?_
      split
      · next n hn =>
        refine (Ok.need (Array.getElem?_eq_getElem (inside_lt hn))).bind fun _ e => ?_
        subst e
        exact g.put' hpc ha (map_key hxs (hc.1.2 ▸ ha) _ (Array.getElem_mem _))
      · trivial
    · cases hc
  case Join => exact (g.text hc.1.2).bind fun _ _ => (g.text hc.2).bind fun _ _ => g.put' hpc hc.1.1 .text
  case LenT => exact (g.text hc.2).bind fun _ _ => Ok.whole.bind fun _ _ => g.put' hpc hc.1 .int
  case IntT => exact (g.int hc.2).bind fun _ _ => g.put' hpc hc.1 .text

/-! ## A whole run -/

/-- The state after `n` steps, if it hasn't ended. -/
def Module.after (m : Module) (s : State) : Nat → Run State
  | 0 => .ok s
  | n + 1 => m.step s >>= (m.after · n)

theorem start_good (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) :
    Good m f.result (m.start f steps) :=
  have hf := func_good hm h
  ⟨hf, func_size hf, start_slots, rfl, fun n row h => by simp [Module.start] at h⟩

/-- However many steps a checked module takes, each register holds a value of its type, or it ended in a good way. -/
theorem after_good (hm : m.check = true) (g : Good m last s) (n : Nat) : Ok m last (m.after s n) (Good m last) := by
  induction n generalizing s with
  | zero => exact g
  | succ n ih => exact (step_good hm g).bind fun _ g' => ih g'

theorem run_good (hm : m.check = true) (g : Good m last s) (h : m.run s = some e) : EndGood m last e := by
  refine Module.run.partial_correctness m (fun s e => Good m last s → EndGood m last e) ?_ s e h g
  intro run ih s e h g
  have hs := step_good hm g
  split at h
  · next s' hs' => rw [hs'] at hs; exact ih s' e h hs
  · next e' hs' => rw [hs'] at hs; cases h; exact hs

/-- A function without inputs of a module that passes the check never ends in `wrong`. -/
theorem never_wrong (hm : m.check = true) {k : Nat} (h : m.funcs[k]? = some f) (steps : Nat) :
    m.run (m.start f steps) ≠ some .wrong := fun hr => run_good hm (start_good hm h) hr

end Drip
