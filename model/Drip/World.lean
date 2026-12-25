import Drip.Run

/-! What is true of all that tasks have together: records, scopes, states and notes, made by any number of versions.

A value has a type *in a version*. `Has.same` carries it over to another version whose type looks the same, and `Grows` says
which changes by others leave the values of a waiting task as they were. -/

namespace Drip

variable {m : Module} {w w' : World}

/-! ## Values -/

/-- The value has the type in version `m`. A row counts by the record it was made for, maybe in another version. -/
inductive Has (m : Module) (w : World) : Value → Ty → Prop where
  | int : Has m w (.int n) .int
  | num : Has m w (.num x) .num
  | bool : Has m w (.bool b) .bool
  | text : Has m w (.text t) .text
  | list : (∀ item, m.ty t = some item → ∀ x ∈ xs, Has m w x item) → Has m w (.list xs) (.list t)
  | map : (∀ key, m.ty k = some key → ∀ x ∈ xs, Has m w x.1.value key) →
      (∀ value, m.ty v = some value → ∀ x ∈ xs, Has m w x.2 value) → Has m w (.map xs) (.map k v)
  | zeroRow : Has m w (.record 0) (.record r)
  | row : w.rows[n]? = some row → Same row.mod m (.record row.record) (.record r) → Has m w (.record (n + 1)) (.record r)
  | nil : Has m w .nil (.opt t)
  | some : (∀ value, m.ty t = some value → Has m w x value) → Has m w (.some x) (.opt t)
  | noScope : Has m w (.scope 0) (.scope k)
  | scope : w.scopes[n]? = some x → m.path k.toNat = some x.path → Has m w (.scope n) (.scope k)
  /-- What it took along are the fields of that case. -/
  | func : m.caseOf (some (.func of)) k = some (case, types) → types.size = along.size →
      (∀ (j : Nat) t type v, types[j]? = some t → m.ty t = some type → along[j]? = some v → Has m w v type) →
      Has m w (.func k along) (.func of)
  | noFunc : Has m w .noFunc (.func of)

/-- The fields of a row: as many as there are types, and each of its type. -/
def Fields (m : Module) (w : World) (types : Array UInt16) (values : Array Value) : Prop :=
  types.size = values.size ∧
  ∀ (j : Nat) t type v, types[j]? = some t → m.ty t = some type → values[j]? = some v → Has m w v type

/-- As many values as types, and each of its type. -/
def Fit (m : Module) (w : World) (types : Array (Option Ty)) (values : Array Value) : Prop :=
  values.size = types.size ∧ ∀ (j : Nat) v, values[j]? = some v → ∃ type, types[j]? = some (some type) ∧ Has m w v type

/-- The same for types by their numbers -/
def Results (m : Module) (w : World) (types : Array UInt16) (values : Array Value) : Prop :=
  values.size = types.size ∧
  ∀ (j : Nat) v, values[j]? = some v → ∃ type, types[j]?.bind m.ty = some type ∧ Has m w v type

theorem Results.fit (h : Results m w types values) : Fit m w (types.map m.ty) values := by
  refine ⟨by simpa using h.1, fun j v hv => ?_⟩
  obtain ⟨type, ht, hv⟩ := h.2 j v hv
  obtain ⟨t, ht, hty⟩ := Option.bind_eq_some_iff.mp ht
  exact ⟨type, by simp [ht, hty], hv⟩

theorem Fit.results (h : Fit m w (types.map m.ty) values) : Results m w types values := by
  refine ⟨by simpa using h.1, fun j v hv => ?_⟩
  obtain ⟨type, ht, hv⟩ := h.2 j v hv
  obtain ⟨t, ht, hty⟩ := by simpa [Array.getElem?_map] using ht
  exact ⟨type, by simp [ht, hty], hv⟩

theorem case_some (h : m.caseOf t k = some (case, types)) : ∃ of x, t = some (.func of) ∧ m.values[of.toNat]? = some x ∧
    x.cases[k]? = some case ∧ m.along case = some types := by
  unfold Module.caseOf at h
  split at h
  · next of =>
    simp only [Option.bind_eq_some_iff, Option.map_eq_some_iff] at h
    obtain ⟨case', ⟨x, hx, hc⟩, types', ht, e⟩ := h
    cases e
    exact ⟨of, x, rfl, hx, hc, ht⟩
  · cases h

/-- The same case of a type that looks the same takes the same along. -/
theorem same_case {m m' : Module} (hr : ∀ a b, R a b → AlikeParts m m' R a b) (h : R (.func f) (.func g))
    (hc : m.caseOf (some (.func f)) k = some (case, types)) :
    ∃ case' types', m'.caseOf (some (.func g)) k = some (case', types') ∧ AlikeRow m m' R types types' := by
  obtain ⟨_, x, e, hx, hc, ht⟩ := case_some hc
  cases e
  obtain ⟨x', y, hx', hy, _, _, _, hsize, hall⟩ := hr _ _ h
  rw [hx] at hx'; cases hx'
  have hlt : k < y.cases.size := hsize ▸ (Array.getElem?_eq_some_iff.mp hc).1
  have hd := Array.getElem?_eq_getElem hlt
  have ha := hall k _ _ hc hd
  suffices ∃ types', m'.along y.cases[k] = some types' ∧ AlikeRow m m' R types types' by
    obtain ⟨types', h1, h2⟩ := this
    exact ⟨y.cases[k], types', by simp only [Module.caseOf, hy, hd, h1, Option.bind_some, Option.map_some], h2⟩
  unfold Module.along at ht ⊢
  cases h1 : case.takes with
  | none =>
    cases h2 : y.cases[k].takes with
    | none => rw [h1] at ht; cases ht; exact ⟨_, rfl, rfl, fun j t u ht => by simp at ht⟩
    | some s => rw [h1, h2] at ha; exact ha.elim
  | some r =>
    cases h2 : y.cases[k].takes with
    | none => rw [h1, h2] at ha; exact ha.elim
    | some s =>
      rw [h1, h2] at ha
      obtain ⟨p, q, hp, hq, _, hf⟩ := hr _ _ ha
      simp only [h1, Module.fieldsOf, hp, Option.map_some, Option.some.injEq] at ht
      subst ht
      exact ⟨q.fields, by simp only [Module.fieldsOf, hq, Option.map_some], hf⟩

/-- A value of a type is one of each type that looks the same, in whatever version. -/
theorem Has.same (h : Has m w v type) (hs : Same m m' type type') : Has m' w v type' := by
  induction h generalizing type' with
  | int => obtain ⟨_, _, h⟩ := hs; cases h; exact .int
  | num => obtain ⟨_, _, h⟩ := hs; cases h; exact .num
  | bool => obtain ⟨_, _, h⟩ := hs; cases h; exact .bool
  | text => obtain ⟨_, _, h⟩ := hs; cases h; exact .text
  | list _ ih =>
    obtain ⟨R, hr, h⟩ := hs
    cases h with
    | list h1 h2 h => exact .list fun _ h3 y hy => by rw [h2] at h3; cases h3; exact ih _ h1 y hy ⟨R, hr, h⟩
  | map _ _ ih ih' =>
    obtain ⟨R, hr, h⟩ := hs
    cases h with
    | map h1 h2 h h3 h4 h' =>
      exact .map (fun _ h5 y hy => by rw [h2] at h5; cases h5; exact ih _ h1 y hy ⟨R, hr, h⟩)
        (fun _ h5 y hy => by rw [h4] at h5; cases h5; exact ih' _ h3 y hy ⟨R, hr, h'⟩)
  | zeroRow => obtain ⟨_, _, h⟩ := hs; cases h; exact .zeroRow
  | row hn hr =>
    have := hs
    obtain ⟨_, _, h⟩ := hs; cases h
    exact .row hn (hr.trans this)
  | nil => obtain ⟨_, _, h⟩ := hs; cases h; exact .nil
  | some _ ih =>
    obtain ⟨R, hr, h⟩ := hs
    cases h with
    | opt h1 h2 h => exact .some fun _ h3 => by rw [h2] at h3; cases h3; exact ih _ h1 ⟨R, hr, h⟩
  | noScope => obtain ⟨_, _, h⟩ := hs; cases h; exact .noScope
  | scope hn hp =>
    obtain ⟨_, _, h⟩ := hs
    cases h with
    | scope h1 h2 => rw [hp] at h1; cases h1; exact .scope hn h2
  | func hc hsize _ ih =>
    obtain ⟨R, hr, h⟩ := hs
    cases h with
    | func h =>
      obtain ⟨case', types', hc', hs, hall⟩ := same_case hr h hc
      refine .func hc' (hs.symm.trans hsize) fun j u type v hu hty hv => ?_
      have ht := Array.getElem?_eq_getElem (hs.symm ▸ (Array.getElem?_eq_some_iff.mp hu).1)
      obtain ⟨a, b, ha, hb, hab⟩ := hall j _ u ht hu
      rw [hty] at hb; cases hb
      exact ih j _ a v ht ha hv ⟨R, hr, hab⟩
  | noFunc => obtain ⟨_, _, h⟩ := hs; cases h; exact .noFunc

theorem zero_has {t : UInt16} (h : m.ty t = some type) : Has m w (m.zero t) type := by
  simp only [Module.zero, h, Option.map_some, Option.getD_some]
  cases type <;> simp only [Ty.zero] <;> first | exact .noScope | exact .noFunc | (constructor <;> simp)

/-- A value of a key has its type in every version. -/
inductive Plain : Value → Ty → Prop where
  | int : Plain (.int n) .int
  | bool : Plain (.bool b) .bool
  | text : Plain (.text t) .text

theorem Plain.has (h : Plain v type) : Has m w v type := by cases h <;> constructor

/-- Values of the types of a key are plain. -/
theorem Has.plain (h : Has m w v type) (hk : type.isKey = true) : Plain v type := by
  cases h <;> first | exact .int | exact .bool | exact .text | simp [Ty.isKey] at hk

/-! ## The world -/

/-- Its key has the types that the path says, and the scope around it has the rest of the path. -/
def ScopeGood (w : World) (x : Scope) : Prop :=
  ∀ name keys rest, x.path = (name, keys) :: rest →
    x.key.size = keys.size ∧ (∀ (j : Nat) v, x.key[j]? = some v → ∃ type, keys[j]? = some (some type) ∧ Plain v type) ∧
    ∃ y, w.scopes[x.parent]? = some y ∧ y.path = rest

/-- Values that the state with this number can hold, by the version that had it first -/
def StateFits (w : World) (place : Nat) (values : Array Value) : Prop :=
  ∃ m k state types, w.known[place]? = some (m, k) ∧ m.stateAt k = some (state, types) ∧ Results m w types values

def NoteGood (w : World) : Note → Prop
  | .state _ place old => StateFits w place old
  | .field n k old => ∃ row types t type, w.rows[n]? = some row ∧ row.mod.fieldsOf row.record = some types ∧
      types[k]? = some t ∧ row.mod.ty t = some type ∧ Has row.mod w old type

structure WorldGood (w : World) : Prop where
  rows : ∀ (n : Nat) row, w.rows[n]? = some row →
    row.mod.check = true ∧ ∃ types, row.mod.fieldsOf row.record = some types ∧ Fields row.mod w types row.fields
  known : ∀ (g : Nat) m k, w.known[g]? = some (m, k) → m.check = true
  scopes : ∀ (n : Nat) x, w.scopes[n]? = some x → ScopeGood w x
  zero : w.scopes[0]? = none
  app : ∃ x, w.scopes[1]? = some x ∧ x.path = []
  states : ∀ (n g : Nat) values, w.states[(n, g)]? = some values → StateFits w g values
  notes : ∀ note ∈ w.notes, NoteGood w note

/-- What stays, whatever others do: a row keeps its record, a scope its kind, and a number of a state what it stands for.
What is in rows and states can be anything else. -/
structure Grows (w w' : World) : Prop where
  rows : ∀ (n : Nat) row, w.rows[n]? = some row → ∃ row', w'.rows[n]? = some row' ∧ row'.mod = row.mod ∧ row'.record = row.record
  scopes : ∀ (n : Nat) x, w.scopes[n]? = some x → ∃ x', w'.scopes[n]? = some x' ∧ x'.path = x.path
  known : ∀ (g : Nat) x, w.known[g]? = some x → w'.known[g]? = some x

theorem Grows.rfl : Grows w w :=
  ⟨fun _ row h => ⟨row, h, Eq.refl _, Eq.refl _⟩, fun _ x h => ⟨x, h, Eq.refl _⟩, fun _ _ h => h⟩

theorem Grows.trans (h : Grows w w') (h' : Grows w' w'') : Grows w w'' := by
  refine ⟨fun n row hn => ?_, fun n x hn => ?_, fun g x hg => h'.known g x (h.known g x hg)⟩
  · obtain ⟨a, ha, e1, e2⟩ := h.rows n row hn
    obtain ⟨b, hb, e3, e4⟩ := h'.rows n a ha
    exact ⟨b, hb, e3.trans e1, e4.trans e2⟩
  · obtain ⟨a, ha, e1⟩ := h.scopes n x hn
    obtain ⟨b, hb, e2⟩ := h'.scopes n a ha
    exact ⟨b, hb, e2.trans e1⟩

theorem Has.grow (g : Grows w w') (h : Has m w v type) : Has m w' v type := by
  induction h with
  | int => exact .int
  | num => exact .num
  | bool => exact .bool
  | text => exact .text
  | list _ ih => exact .list ih
  | map _ _ ihk ihv => exact .map ihk ihv
  | zeroRow => exact .zeroRow
  | row h hr => obtain ⟨row', h', e, e'⟩ := g.rows _ _ h; exact .row h' (by rw [e, e']; exact hr)
  | nil => exact .nil
  | some _ ih => exact .some ih
  | noScope => exact .noScope
  | scope h hp => obtain ⟨x', h', e⟩ := g.scopes _ _ h; exact .scope h' (hp.trans (congrArg _ e.symm))
  | func h h' _ ih => exact .func h h' ih
  | noFunc => exact .noFunc

theorem Fields.grow (g : Grows w w') (h : Fields m w types values) : Fields m w' types values :=
  ⟨h.1, fun j t type v ht hty hv => (h.2 j t type v ht hty hv).grow g⟩

theorem Results.grow (g : Grows w w') (h : Results m w types values) : Results m w' types values :=
  ⟨h.1, fun j v hv => (h.2 j v hv).imp fun _ h => ⟨h.1, h.2.grow g⟩⟩

theorem Fit.grow (g : Grows w w') (h : Fit m w types values) : Fit m w' types values :=
  ⟨h.1, fun j v hv => (h.2 j v hv).imp fun _ h => ⟨h.1, h.2.grow g⟩⟩

theorem StateFits.grow (g : Grows w w') (h : StateFits w place values) : StateFits w' place values := by
  obtain ⟨m, k, state, types, h1, h2, h3⟩ := h
  exact ⟨m, k, state, types, g.known _ _ h1, h2, h3.grow g⟩

theorem ScopeGood.grow (g : Grows w w') (h : ScopeGood w x) : ScopeGood w' x := fun name keys rest e => by
  obtain ⟨h1, h2, y, hy, e⟩ := h name keys rest e
  obtain ⟨y', hy', e'⟩ := g.scopes _ _ hy
  exact ⟨h1, h2, y', hy', e'.trans e⟩

theorem NoteGood.grow (g : Grows w w') (h : NoteGood w note) : NoteGood w' note := by
  cases note with
  | state scope place old => exact StateFits.grow g h
  | field n k old =>
    obtain ⟨row, types, t, type, h1, h2, h3, h4, h5⟩ := h
    obtain ⟨row', h1', e, e'⟩ := g.rows _ _ h1
    exact ⟨row', types, t, type, h1', by rw [e, e']; exact h2, h3, by rw [e]; exact h4, by rw [e]; exact h5.grow g⟩

/-- The values of a state as version `m` knows it, with `places` the numbers of its states -/
def PlacesGood (m : Module) (w : World) (places : Array Nat) : Prop :=
  ∀ (k : Nat) state types, m.stateAt k = some (state, types) →
    ∃ (g : Nat) (old : Module) (j : Nat), places[k]? = some g ∧ w.known[g]? = some (old, j) ∧ SameState old j m k

theorem PlacesGood.grow (g : Grows w w') (h : PlacesGood m w places) : PlacesGood m w' places := fun k state types hk => by
  obtain ⟨p, old, j, h1, h2, h3⟩ := h k state types hk
  exact ⟨p, old, j, h1, g.known _ _ h2, h3⟩

/-- **What a state holds has the types that this version knows,** also when another version set it. -/
theorem state_read (hw : WorldGood w) (hp : PlacesGood m w places)
    (hk : m.stateAt k = some (state, types)) (hg : places[k]? = some g)
    (ht : ∀ t ∈ types, (m.ty t).isSome = true) : Results m w types (m.held w n g types) := by
  unfold Module.held
  cases hv : w.states[(n, g)]? with
  | none =>
    refine ⟨by simp, fun j v hv => ?_⟩
    simp only [Option.getD_none, Array.getElem?_map, Option.map_eq_some_iff] at hv
    obtain ⟨t, hj, e⟩ := hv
    obtain ⟨type, hty⟩ := Option.isSome_iff_exists.mp (ht t (Array.mem_of_getElem? hj))
    exact ⟨type, by simp [hj, hty], e ▸ zero_has hty⟩
  | some values =>
    obtain ⟨old, j, x, xs, h1, h2, h3⟩ := hw.states n g values hv
    obtain ⟨g', old', j', h4, h5, h6⟩ := hp k state types hk
    rw [hg] at h4; cases h4
    rw [h1] at h5; cases h5
    obtain ⟨_, _, _, _, _, h7, h8, _, _, _, _, hsize, hall⟩ := h6
    rw [h2] at h7; cases h7
    rw [hk] at h8; cases h8
    refine ⟨h3.1.trans hsize, fun i v hv => ?_⟩
    obtain ⟨type, ht, hv'⟩ := h3.2 i v hv
    obtain ⟨t, ht, hty⟩ := Option.bind_eq_some_iff.mp ht
    have hlt := hsize ▸ (Array.getElem?_eq_some_iff.mp ht).1
    obtain ⟨a, b, ha, hb, hab⟩ := hall i t _ ht (Array.getElem?_eq_getElem hlt)
    rw [hty] at ha; cases ha
    exact ⟨b, by rw [Array.getElem?_eq_getElem hlt]; exact hb, hv'.same hab⟩

/-- Values with the types that this version knows can be put in a state, and every version can read them. -/
theorem state_write (hp : PlacesGood m w places) (hk : m.stateAt k = some (state, types)) (hg : places[k]? = some g)
    (h : Results m w types values) : StateFits w g values := by
  obtain ⟨g', old, j, h4, h5, h6⟩ := hp k state types hk
  rw [hg] at h4; cases h4
  obtain ⟨x, xs, _, _, _, h7, h8, _, _, _, _, hsize, hall⟩ := h6
  rw [hk] at h8; cases h8
  refine ⟨old, j, x, xs, h5, h7, h.1.trans hsize.symm, fun i v hv => ?_⟩
  obtain ⟨type, ht, hv'⟩ := h.2 i v hv
  obtain ⟨t, ht, hty⟩ := Option.bind_eq_some_iff.mp ht
  have hlt := hsize.symm ▸ (Array.getElem?_eq_some_iff.mp ht).1
  obtain ⟨a, b, ha, hb, hab⟩ := hall i _ t (Array.getElem?_eq_getElem hlt) ht
  rw [hty] at hb; cases hb
  exact ⟨a, by rw [Array.getElem?_eq_getElem hlt]; exact ha, hv'.same hab.symm⟩

theorem known_state (hm : m.check = true) (hk : m.stateAt k = some (state, types)) :
    (∃ p, m.path state.scope.toNat = some p) ∧ (∀ t ∈ types, (m.ty t).isSome = true) ∧ 0 < types.size := by
  obtain ⟨x, hx, h⟩ := Option.bind_eq_some_iff.mp hk
  obtain ⟨types', hh, e⟩ := Option.map_eq_some_iff.mp h
  cases e
  obtain ⟨f, hf, e⟩ := Option.map_eq_some_iff.mp hh
  subst e
  have hm' := hm
  simp only [Module.check, Module.checkTables, Bool.and_eq_true] at hm
  have hs := Array.all_eq_true_iff_forall_mem.mp hm.1.1.2.1.1.1.1.1.2 _ (Array.mem_of_getElem? hx)
  simp only [Module.checkState, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, hf, Option.any_some, bne_iff_ne] at hs
  refine ⟨path_some (tables_good hm') _ (hs.1.imp (fun e => by rw [e]; rfl) id), ?_, Nat.pos_of_ne_zero hs.2.1.2⟩
  · have := Array.all_eq_true_iff_forall_mem.mp hm.2 f (Array.mem_of_getElem? hf)
    simp only [Module.checkFunc, Module.checkShape, Bool.and_eq_true] at this
    exact Array.all_eq_true_iff_forall_mem.mp this.1.1.1.1.1.1.1.2

/-! ## Changes -/

/-- Any change that keeps rows, scopes and numbers, when what is new is good -/
theorem WorldGood.change (h : WorldGood w) (g : Grows w w')
    (rows : ∀ (n : Nat) row, w'.rows[n]? = some row → w.rows[n]? = some row ∨ (row.mod.check = true ∧
      ∃ types, row.mod.fieldsOf row.record = some types ∧ Fields row.mod w' types row.fields))
    (known : ∀ (n : Nat) m k, w'.known[n]? = some (m, k) → w.known[n]? = some (m, k) ∨ m.check = true)
    (scopes : ∀ (n : Nat) x, w'.scopes[n]? = some x → w.scopes[n]? = some x ∨ (n ≠ 0 ∧ ScopeGood w' x))
    (states : ∀ (n g : Nat) values, w'.states[(n, g)]? = some values → w.states[(n, g)]? = some values ∨ StateFits w' g values)
    (notes : ∀ note ∈ w'.notes, note ∈ w.notes ∨ NoteGood w' note) : WorldGood w' := by
  refine ⟨fun n row hn => ?_, fun n m k hn => ?_, fun n x hn => ?_, ?_, ?_, fun n g' values hn => ?_, fun note hn => ?_⟩
  · rcases rows n row hn with h' | h'
    · obtain ⟨h1, types, h2, h3⟩ := h.rows n row h'
      exact ⟨h1, types, h2, h3.grow g⟩
    · exact h'
  · rcases known n m k hn with h' | h'
    · exact h.known n m k h'
    · exact h'
  · rcases scopes n x hn with h' | h'
    · exact (h.scopes n x h').grow g
    · exact h'.2
  · cases hn : w'.scopes[0]? with
    | none => rfl
    | some x =>
      rcases scopes 0 x hn with h' | h'
      · rw [h.zero] at h'; cases h'
      · exact absurd rfl h'.1
  · obtain ⟨x, hx, e⟩ := h.app
    obtain ⟨x', hx', e'⟩ := g.scopes _ _ hx
    exact ⟨x', hx', e'.trans e⟩
  · rcases states n g' values hn with h' | h'
    · exact (h.states n g' values h').grow g
    · exact h'
  · rcases notes note hn with h' | h'
    · exact (h.notes note h').grow g
    · exact h'

/-- What `New` does -/
def World.push (w : World) (row : Row) : World := { w with rows := w.rows.push row }

theorem grows_push {row : Row} : Grows w (w.push row) := by
  refine ⟨fun n old h => ?_, Grows.rfl.scopes, Grows.rfl.known⟩
  obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
  exact ⟨old, by simp only [World.push]; rw [Array.getElem?_push_lt hlt, e], rfl, rfl⟩

theorem WorldGood.push (h : WorldGood w) {row : Row} (hm : row.mod.check = true)
    (hr : row.mod.fieldsOf row.record = some types) (hf : Fields row.mod w types row.fields) : WorldGood (w.push row) := by
  refine h.change grows_push (fun n old hn => ?_) (fun _ _ _ h => .inl h) (fun _ _ h => .inl h) (fun _ _ _ h => .inl h)
    fun _ h => .inl h
  simp only [World.push] at hn
  rw [Array.getElem?_push] at hn
  split at hn
  · cases hn; exact .inr ⟨hm, types, hr, hf.grow grows_push⟩
  · exact .inl hn

theorem Fields.set (h : Fields m w types values)
    (hv : ∀ t type, types[r]? = some t → m.ty t = some type → Has m w v type) :
    Fields m w types (values.setIfInBounds r v) := by
  refine ⟨by simpa using h.1, fun j t type x ht hty hx => ?_⟩
  rw [Array.getElem?_setIfInBounds] at hx
  split at hx
  · next e =>
    subst e
    split at hx
    · cases hx; exact hv t type ht hty
    · cases hx
  · exact h.2 j t type x ht hty hx

/-- Another value in one field, by a script or by undo -/
theorem grows_modify {k : Nat} {v : Value} (hr : w'.rows = w.rows.modify n fun row =>
      { row with fields := row.fields.setIfInBounds k v }) (hs : w'.scopes = w.scopes) (hk : w'.known = w.known) :
    Grows w w' := by
  refine ⟨fun j row h => ?_, by rw [hs]; exact Grows.rfl.scopes, by rw [hk]; exact Grows.rfl.known⟩
  by_cases e : n = j
  · exact ⟨{ row with fields := row.fields.setIfInBounds k v }, by simp [hr, Array.getElem?_modify, e, h], rfl, rfl⟩
  · exact ⟨row, by simp [hr, Array.getElem?_modify, e, h], rfl, rfl⟩

theorem modify_good (h : WorldGood w) (g : Grows w w')
    (hrow : w.rows[n]? = some row) (ht : row.mod.fieldsOf row.record = some types)
    (hv : ∀ t type, types[k]? = some t → row.mod.ty t = some type → Has row.mod w v type)
    (j : Nat) (new : Row)
    (hj : (w.rows.modify n fun row => { row with fields := row.fields.setIfInBounds k v })[j]? = some new) :
    w.rows[j]? = some new ∨ (new.mod.check = true ∧
      ∃ types, new.mod.fieldsOf new.record = some types ∧ Fields new.mod w' types new.fields) := by
  rw [Array.getElem?_modify] at hj
  split at hj
  · next e =>
    subst e
    simp only [hrow, Option.map_some, Option.some.injEq] at hj
    subst hj
    obtain ⟨h1, types', h2, h3⟩ := h.rows _ _ hrow
    rw [ht] at h2; cases h2
    exact .inr ⟨h1, types, ht, (h3.set hv).grow g⟩
  · exact .inl hj

/-- Field `k` of a record, for the version that made it and for one that knows the same record -/
theorem same_field {r r' : UInt16} {types types' : Array UInt16} (hs : Same m' m (.record r') (.record r)) (hr' : m'.fieldsOf r' = some types')
    (hr : m.fieldsOf r = some types) {k : Nat} (ht : types[k]? = some t) (hty : m.ty t = some type) :
    ∃ (u : UInt16) (type' : Ty), types'[k]? = some u ∧ m'.ty u = some type' ∧ Same m' m type' type := by
  obtain ⟨R, hR, h⟩ := hs
  cases h with
  | record h =>
    obtain ⟨x, y, hx, hy, _, hsize, hf⟩ := hR _ _ h
    simp only [Module.fieldsOf, hx, hy, Option.map_some, Option.some.injEq] at hr hr'
    subst hr hr'
    have hlt := hsize.symm ▸ (Array.getElem?_eq_some_iff.mp ht).1
    obtain ⟨a, b, ha, hb, hab⟩ := hf k _ t (Array.getElem?_eq_getElem hlt) ht
    rw [hty] at hb; cases hb
    exact ⟨_, a, Array.getElem?_eq_getElem hlt, ha, R, hR, hab⟩

/-- What `SetF` does -/
theorem setField_good (h : WorldGood w) (hrow : w.rows[n]? = some row) (ht : row.mod.fieldsOf row.record = some types)
    (hold : row.fields[k]? = some old) (hv : ∀ t type, types[k]? = some t → row.mod.ty t = some type → Has row.mod w v type) :
    WorldGood (w.setField n k old v) ∧ Grows w (w.setField n k old v) := by
  have g : Grows w (w.setField n k old v) := grows_modify rfl rfl rfl
  refine ⟨h.change g (modify_good h g hrow ht hv) (fun _ _ _ h => .inl h) (fun _ _ h => .inl h) (fun _ _ _ h => .inl h)
    fun note hn => ?_, g⟩
  simp only [World.setField] at hn
  split at hn
  · exact .inl hn
  · rcases List.mem_cons.mp hn with e | hn
    · subst e
      refine .inr (NoteGood.grow g ?_)
      obtain ⟨h1, types', h2, h3⟩ := h.rows _ _ hrow
      rw [ht] at h2; cases h2
      have hlt : k < types.size := by rw [h3.1]; exact (Array.getElem?_eq_some_iff.mp hold).1
      have hj := Array.getElem?_eq_getElem hlt
      obtain ⟨x, hx, e⟩ := Option.map_eq_some_iff.mp ht
      obtain ⟨type, hty⟩ := Option.isSome_iff_exists.mp
        ((tables_good h1).fields hx _ (by rw [e]; exact Array.mem_of_getElem? hj))
      exact ⟨row, types, _, type, hrow, ht, hj, hty, h3.2 _ _ type _ hj hty hold⟩
    · exact .inl hn

/-- What `SetS` does -/
theorem setState_good (h : WorldGood w) (hold : StateFits w g old) (hnew : StateFits w g new) :
    WorldGood (w.setState n g old new) ∧ Grows w (w.setState n g old new) := by
  have gr : Grows w (w.setState n g old new) := ⟨Grows.rfl.rows, Grows.rfl.scopes, Grows.rfl.known⟩
  refine ⟨h.change gr (fun _ _ h => .inl h) (fun _ _ _ h => .inl h) (fun _ _ h => .inl h) (fun n' g' values hv => ?_)
    fun note hn => ?_, gr⟩
  · simp only [World.setState, Std.HashMap.getElem?_insert, beq_iff_eq, Prod.mk.injEq] at hv
    split at hv
    · next e => obtain ⟨_, e⟩ := e; subst e; cases hv; exact .inr (hnew.grow gr)
    · exact .inl hv
  · rcases List.mem_cons.mp hn with e | hn
    · subst e; exact .inr (StateFits.grow gr hold)
    · exact .inl hn

/-- A kind, and the kinds around it -/
theorem path_kind {k : Nat} {kind : Kind} (hk : m.kind? k = some kind) (hp : m.path k = some p) :
    ∃ rest, p = ((kind.name, kind.many), kind.key.map m.ty) :: rest ∧ m.path kind.parent.toNat = some rest := by
  unfold Module.kind? at hk
  split at hk
  · cases hk
  · next h0 =>
    rw [Module.path] at hp
    simp only [h0, ite_false, hk] at hp
    split at hp
    · obtain ⟨rest, hr, e⟩ := Option.map_eq_some_iff.mp hp
      exact ⟨rest, e.symm, hr⟩
    · cases hp

/-! ## Versions -/

theorem new_good : WorldGood {} := by
  have app : ∀ (n : Nat) x, (({} : World).scopes)[n]? = some x → n = 1 ∧ x.path = [] := fun n x h => by
    simp only [Std.HashMap.insertMany_cons, Std.HashMap.insertMany_nil, Std.HashMap.getElem?_insert] at h
    split at h
    · next e => cases h; exact ⟨(by simpa using e : 1 = n).symm, rfl⟩
    · simp at h
  refine ⟨fun n row h => by simp at h, fun g m k h => by simp at h, fun n x h name keys rest e => ?_, ?_, ?_,
    fun n g values h => by simp at h, fun note h => by simp at h⟩
  · rw [(app n x h).2] at e; cases e
  · cases h : (({} : World).scopes)[0]? with
    | none => rfl
    | some x => cases (app 0 x h).1
  · exact ⟨{ path := [], parent := 0, key := #[] }, by simp, rfl⟩

theorem grows_known (hg : ∀ (g : Nat) x, w.known[g]? = some x → known[g]? = some x) : Grows w { w with known } :=
  ⟨Grows.rfl.rows, Grows.rfl.scopes, hg⟩

/-- Loading a version changes no value, and gives each of its states a number that stands for the same state in every version. -/
theorem load_good (hm : m.check = true) (h : WorldGood w) :
    WorldGood (w.load m).1 ∧ Grows w (w.load m).1 ∧ PlacesGood m (w.load m).1 (w.load m).2 := by
  unfold World.load
  dsimp only
  generalize hf : (fun (x : World × Array Nat) (k : Nat) => _) = f
  suffices ∀ n, n ≤ m.states.size →
      let r := (List.range n).foldl f (w, #[])
      WorldGood r.1 ∧ Grows w r.1 ∧ r.2.size = n ∧ ∀ (k : Nat) state types, k < n → m.stateAt k = some (state, types) →
        ∃ (g : Nat) (old : Module) (j : Nat), r.2[k]? = some g ∧ r.1.known[g]? = some (old, j) ∧ SameState old j m k by
    obtain ⟨h1, h2, _, h3⟩ := this _ (Nat.le_refl _)
    refine ⟨h1, h2, fun k state types hk => h3 k state types ?_ hk⟩
    obtain ⟨x, hx, _⟩ := Option.bind_eq_some_iff.mp hk
    exact (Array.getElem?_eq_some_iff.mp hx).1
  intro n
  induction n with
  | zero => exact fun _ => ⟨h, Grows.rfl, rfl, fun _ _ _ h => absurd h (Nat.not_lt_zero _)⟩
  | succ n ih =>
    intro hn
    obtain ⟨h1, h2, h3, h4⟩ := ih (by omega)
    rw [List.range_succ, List.foldl_append]
    generalize (List.range n).foldl f (w, #[]) = r at h1 h2 h3 h4
    obtain ⟨r, places⟩ := r
    simp only [List.foldl_cons, List.foldl_nil]
    subst hf
    dsimp only at h1 h2 h3 h4 ⊢
    split
    · next place hp =>
      refine ⟨h1, h2, by simp [h3], fun k state types hk hs => ?_⟩
      by_cases e : k = n
      · subst e
        obtain ⟨hlt, hp, _⟩ := Array.findIdx?_eq_some_iff_getElem.mp hp
        simp only [Array.size_map] at hlt
        simp only [Array.getElem_map] at hp
        exact ⟨place, _, _, by simp [← h3], h2.known _ _ (Array.getElem?_eq_getElem hlt), sameState_right hp⟩
      · obtain ⟨g, old, j, h5, h6, h7⟩ := h4 k state types (by omega) hs
        exact ⟨g, old, j, by rw [Array.getElem?_push_lt (Array.getElem?_eq_some_iff.mp h5).1]
                             exact congrArg some (Array.getElem?_eq_some_iff.mp h5).2, h6, h7⟩
    · have more : ∀ (g : Nat) x, r.known[g]? = some x → (r.known.push (m, n))[g]? = some x := fun g x hg => by
        obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp hg
        rw [Array.getElem?_push_lt hlt, e]
      refine ⟨h1.change (grows_known more) (fun _ _ h => .inl h) (fun g old j hg => ?_) (fun _ _ h => .inl h)
        (fun _ _ _ h => .inl h) (fun _ h => .inl h), h2.trans (grows_known more), by simp [h3], fun k state types hk hs => ?_⟩
      · dsimp only at hg
        rw [Array.getElem?_push] at hg
        split at hg
        · cases hg; exact .inr hm
        · exact .inl hg
      · by_cases e : k = n
        · subst e
          refine ⟨r.known.size, m, k, by simp [← h3], by simp, ?_⟩
          obtain ⟨⟨p, hp⟩, ht, _⟩ := known_state hm hs
          refine ⟨state, types, state, types, p, hs, hs, rfl, rfl, hp, hp, rfl, fun i t u h5 h6 => ?_⟩
          rw [h5] at h6; cases h6
          obtain ⟨type, hty⟩ := Option.isSome_iff_exists.mp (ht t (Array.mem_of_getElem? h5))
          exact ⟨type, type, hty, hty, Same.rfl (tables_good hm) hty⟩
        · obtain ⟨g, old, j, h5, h6, h7⟩ := h4 k state types (by omega) hs
          exact ⟨g, old, j, by rw [Array.getElem?_push_lt (Array.getElem?_eq_some_iff.mp h5).1]
                               exact congrArg some (Array.getElem?_eq_some_iff.mp h5).2, more _ _ h6, h7⟩

end Drip
