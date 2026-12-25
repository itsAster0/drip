import Drip.Saved
import Drip.Proof

/-! The proof that reading what an older release saved never gives a value of a wrong type: `saved_good`, and `state_good` for the state that
it goes to.

`Fits` says it for the slots of a shape. While records are found but not read yet, they have zeros in their fields, so the world is good at any time
(`Inv`). The rest follows the shapes: the check of the module says what the slots of each are made of, and `compare` that the file has the same there. -/

namespace Drip.Saved

variable {m : Module} {w w' : World}

/-! ## Values for slots -/

/-- As many values as types, and each of its type -/
def Fits (m : Module) (w : World) : List (Option Ty) → List Value → Prop
  | [], [] => True
  | t :: types, v :: values => (∃ type, t = some type ∧ Has m w v type) ∧ Fits m w types values
  | _, _ => False

theorem Fits.grow (g : Grows w w') : ∀ {types values}, Fits m w types values → Fits m w' types values
  | [], [], _ => trivial
  | _ :: _, _ :: _, ⟨⟨type, e, h⟩, rest⟩ => ⟨⟨type, e, h.grow g⟩, rest.grow g⟩

theorem Fits.one (h : Has m w v type) : Fits m w [some type] [v] := ⟨⟨type, rfl, h⟩, trivial⟩

theorem Fits.append : ∀ {a b x y}, Fits m w a x → Fits m w b y → Fits m w (a ++ b) (x ++ y)
  | [], _, [], _, _, h => h
  | _ :: _, _, _ :: _, _, ⟨h, rest⟩, h' => ⟨h, rest.append h'⟩

theorem Fits.length : ∀ {types values}, Fits m w types values → values.length = types.length
  | [], [], _ => rfl
  | _ :: _, _ :: _, ⟨_, rest⟩ => congrArg (· + 1) rest.length

theorem Fits.get : ∀ {types values}, Fits m w types values → ∀ {j : Nat} {v}, values[j]? = some v →
    ∃ type, types[j]? = some (some type) ∧ Has m w v type
  | [], [], _, j, _, hv => by simp at hv
  | _ :: _, _ :: _, ⟨⟨type, e, h⟩, rest⟩, 0, _, hv => by simp at hv; subst hv; exact ⟨type, by simp [e], h⟩
  | _ :: _, _ :: _, ⟨_, rest⟩, j + 1, _, hv => by simpa using rest.get (j := j) (by simpa using hv)

theorem Fits.set : ∀ {types values}, Fits m w types values → ∀ {k : Nat},
    (∀ type, types[k]? = some (some type) → Has m w v type) → Fits m w types (values.set k v)
  | [], [], h, _, _ => h
  | _ :: _, _ :: _, ⟨⟨type, e, _⟩, rest⟩, 0, hv => ⟨⟨type, e, hv type (by simp [e])⟩, rest⟩
  | _ :: _, _ :: _, ⟨h, rest⟩, k + 1, hv => ⟨h, rest.set fun type ht => hv type (by simpa using ht)⟩

theorem Fits.results {types : Array UInt16} (h : Fits m w (types.toList.map m.ty) values) : Results m w types values.toArray := by
  refine ⟨by simpa using h.length, fun j v hv => ?_⟩
  obtain ⟨type, ht, hv⟩ := h.get (by simpa using hv)
  refine ⟨type, ?_, hv⟩
  simp only [List.getElem?_map, Array.getElem?_toList, Option.map_eq_some_iff] at ht
  obtain ⟨t, ht, e⟩ := ht
  simp [ht, e]

theorem Fits.fields {types : Array UInt16} (h : Fits m w (types.toList.map m.ty) values) : Fields m w types values.toArray := by
  refine ⟨by simpa using h.length.symm, fun j t type v ht hty hv => ?_⟩
  obtain ⟨type', ht', hv⟩ := h.get (by simpa using hv)
  simp only [List.getElem?_map, Array.getElem?_toList, ht, Option.map_some, hty, Option.some.injEq] at ht'
  exact ht' ▸ hv

theorem Fits.of_all : ∀ {types : List UInt16} {values : List Value}, values.length = types.length →
    (∀ (j : Nat) v, values[j]? = some v → ∃ type, types[j]?.bind m.ty = some type ∧ Has m w v type) → Fits m w (types.map m.ty) values
  | [], [], _, _ => trivial
  | t :: types, v :: values, hl, h => ⟨by simpa using h 0 v rfl, Fits.of_all (by simpa using hl) fun j v hv => by simpa using h (j + 1) v (by simpa using hv)⟩

theorem Fits.of_results {types : Array UInt16} (h : Results m w types values) : Fits m w (types.toList.map m.ty) values.toList :=
  Fits.of_all (by simpa using h.1) fun j v hv => by simpa using h.2 j v (by simpa using hv)

theorem Fits.zeros : ∀ {types : List UInt16}, (∀ t ∈ types, (m.ty t).isSome = true) → Fits m w (types.map m.ty) (types.map m.zero)
  | [], _ => trivial
  | t :: types, h => by
    obtain ⟨type, ht⟩ := Option.isSome_iff_exists.mp (h t (by simp))
    exact ⟨⟨type, ht, zero_has ht⟩, Fits.zeros fun t h' => h t (by simp [h'])⟩

/-! ## What the check says about a shape -/

def typesOf (m : Module) (shape : Shape) : List (Option Ty) := shape.slots.toList.map m.ty

theorem shape_good (hm : m.check = true) {k : Nat} (h : m.shapes[k]? = some shape) : m.checkSaved shape = true := by
  simp only [Module.check, Module.checkTables, Bool.and_eq_true] at hm
  exact Array.all_eq_true_iff_forall_mem.mp hm.1.1.2.1.2.2 _ (Array.mem_of_getElem? h)

theorem same_types {a b : Array UInt16} (h : m.sameTypes a b = true) : a.toList.map m.ty = b.toList.map m.ty := by
  simp only [Module.sameTypes, beq_iff_eq] at h
  simpa using congrArg Array.toList h

theorem one_slot {slots : Array UInt16} (h : slots.size = 1) : slots.toList.map m.ty = [slots[0]?.bind m.ty] := by
  match slots, h with
  | ⟨[t]⟩, _ => simp

theorem record_of (h : m.recordOf t = some (r, types)) : t = some (.record r) ∧ m.fieldsOf r = some types := by
  unfold Module.recordOf at h
  split at h
  · simp only [Option.map_eq_some_iff, Prod.mk.injEq] at h
    obtain ⟨a, h, e, e'⟩ := h
    subst e e'; exact ⟨rfl, h⟩
  · cases h

theorem nodup_of_size [BEq α] [LawfulBEq α] [Hashable α] [LawfulHashable α] : ∀ (l : List α) (s : Std.HashSet α),
    (s.insertMany l).size = s.size + l.length → l.Nodup ∧ ∀ a ∈ l, a ∉ s := by
  have le : ∀ (l : List α) (s : Std.HashSet α), (s.insertMany l).size ≤ s.size + l.length := by
    intro l
    induction l with
    | nil => intro s; simp
    | cons a l ih =>
      intro s
      have := ih (s.insert a)
      have h' : (s.insert a).size ≤ s.size + 1 := Std.HashSet.size_insert_le
      simp only [Std.HashSet.insertMany_cons, List.length_cons]; omega
  intro l
  induction l with
  | nil => intro s _; simp
  | cons a l ih =>
    intro s h
    simp only [Std.HashSet.insertMany_cons, List.length_cons] at h
    have h1 := le l (s.insert a)
    have h2 : (s.insert a).size = if a ∈ s then s.size else s.size + 1 := Std.HashSet.size_insert
    split at h2
    · omega
    · next hn =>
      obtain ⟨h3, h4⟩ := ih (s.insert a) (by omega)
      refine ⟨List.nodup_cons.mpr ⟨fun ha => h4 a ha (by simp), h3⟩, fun b hb => ?_⟩
      rcases List.mem_cons.mp hb with e | hb
      · exact e ▸ hn
      · exact fun hs => h4 b hb (by simp [hs])

theorem apart_nodup [BEq α] [LawfulBEq α] [Hashable α] [LawfulHashable α] {xs : Array α} (h : apart xs = true) : xs.toList.Nodup := by
  simp only [apart, decide_eq_true_eq] at h
  refine (nodup_of_size xs.toList ∅ ?_).1
  rw [Std.HashSet.ofArray_eq_ofList, Std.HashSet.ofList_eq_insertMany_empty] at h
  simpa using h

/-! ## Reading -/

/-- What stays true while a state is read. A record that was found has the type of its shape, and good fields, which are zeros until it's read. -/
structure Inv (r : Reader) (seen : List (Nat × UInt16)) (s : Reading) : Prop where
  world : WorldGood s.world
  found : ∀ f ∈ s.found, (f.old, f.new) ∈ seen ∧ ∃ row shape, s.world.rows[f.row]? = some row ∧ row.mod = r.m ∧
    r.m.shapes[f.new.toNat]? = some shape ∧ shape.slots[0]?.bind r.m.ty = some (.record row.record)

/-- When it starts in a world that has grown from `w` and gives something, that is as `P` says. -/
def Reads (r : Reader) (seen : List (Nat × UInt16)) (w : World) (x : Rd α) (P : World → α → Prop) : Prop :=
  ∀ s a s', Grows w s.world → Inv r seen s → x s = some (a, s') → Inv r seen s' ∧ Grows s.world s'.world ∧ P s'.world a

variable {r : Reader} {seen : List (Nat × UInt16)}

theorem Reads.bind {x : Rd α} {f : α → Rd β} (hx : Reads r seen w x P) (hf : ∀ w' a, Grows w w' → P w' a → Reads r seen w' (f a) Q) :
    Reads r seen w (x >>= f) Q := by
  intro s b s'' g i h
  simp only [Bind.bind, StateT.bind, Option.bind_eq_some_iff] at h
  obtain ⟨⟨a, s'⟩, h1, h2⟩ := h
  obtain ⟨i', g', p⟩ := hx s a s' g i h1
  obtain ⟨i'', g'', q⟩ := hf s'.world a (g.trans g') p s' b s'' Grows.rfl i' h2
  exact ⟨i'', g'.trans g'', q⟩

theorem Reads.pure {a : α} (h : ∀ w', Grows w w' → P w' a) : Reads r seen w (pure a) P := by
  intro s b s' g i h'
  cases h'
  exact ⟨i, Grows.rfl, h _ g⟩

theorem Reads.fail : Reads r seen w (failure : Rd α) P := fun _ _ _ _ _ h => by cases h

theorem Reads.imp {x : Rd α} (h : Reads r seen w x P) (hp : ∀ w' a, Grows w w' → P w' a → Q w' a) : Reads r seen w x Q :=
  fun s a s' g i e => have ⟨i', g', p⟩ := h s a s' g i e; ⟨i', g', hp _ _ (g.trans g') p⟩

theorem Reads.map {x : Rd α} {f : α → β} (h : Reads r seen w x fun w a => P w (f a)) : Reads r seen w (f <$> x) P := by
  intro s b s' g i e
  simp only [Functor.map, StateT.map] at e
  cases h1 : x s with
  | none => rw [h1] at e; cases e
  | some one => rw [h1] at e; cases e; exact h s one.1 one.2 g i h1

theorem Reads.lift {p : Parse α} {P : α → Prop} (h : ∀ bytes a rest, p bytes = some (a, rest) → P a) : Reads r seen w (lift p) fun _ a => P a := by
  intro s a s' _ i e
  simp only [Saved.lift, Option.map_eq_some_iff, Prod.mk.injEq] at e
  obtain ⟨⟨b, rest⟩, h1, e1, e2⟩ := e
  subst e1 e2
  exact ⟨⟨i.world, i.found⟩, Grows.rfl, h _ _ _ h1⟩

theorem Reads.times {x : Rd α} (hx : ∀ w', Grows w w' → Reads r seen w' x P) (hp : ∀ w w' a, Grows w w' → P w a → P w' a) :
    ∀ n, Reads r seen w (times x n) fun w as => ∀ a ∈ as, P w a := by
  intro n
  induction n generalizing w with
  | zero => exact .pure fun _ _ => by simp
  | succ n ih =>
    refine (hx w Grows.rfl).bind fun w1 a g1 h1 => (ih fun w' g => hx w' (g1.trans g)).bind fun w2 as g2 h2 => .pure fun w3 g3 b hb => ?_
    rcases List.mem_cons.mp hb with e | hb
    · subst e; exact hp _ _ _ (g2.trans g3) h1
    · exact hp _ _ _ g3 (h2 b hb)

theorem plain_has : ∀ (kind : UInt8) {bytes v rest}, plain kind bytes = some (v, rest) → Has m w v (kindTy kind) := by
  intro kind bytes v rest h
  unfold plain at h
  unfold kindTy
  split at h <;> simp only [bind, StateT.bind, Option.bind_eq_some_iff] at h <;> obtain ⟨⟨a, b⟩, _, h⟩ := h <;> cases h
  · exact .int
  · exact .num
  · exact .bool
  · exact .text

theorem Reads.make (hm : r.m.check = true) (hr : r.m.fieldsOf record = some types) (h : ∀ w', Grows w w' → Fits r.m w' (types.toList.map r.m.ty) values) :
    Reads r seen w (r.make record values) fun w n => ∃ row, w.rows[n]? = some row ∧ row.mod = r.m ∧ row.record = record := by
  intro s a s' g i e
  cases e
  have g' : Grows s.world (s.world.push { mod := r.m, record, fields := values.toArray }) := grows_push
  refine ⟨⟨i.world.push hm hr (h _ g).fields, fun f hf => ?_⟩, g', ⟨{ mod := r.m, record, fields := values.toArray }, by simp [World.push], rfl, rfl⟩⟩
  obtain ⟨h1, row, shape, h2, h3, h4, h5⟩ := i.found f hf
  obtain ⟨row', h2', e, e'⟩ := g'.rows _ _ h2
  exact ⟨h1, row', shape, h2', e.trans h3, h4, by rw [e']; exact h5⟩

theorem row_has (hm : r.m.check = true) {t : UInt16} (ht : r.m.ty t = some (.record record))
    (h : ∃ row, w.rows[n]? = some row ∧ row.mod = r.m ∧ row.record = record) : Has r.m w (.record (n + 1)) (.record record) := by
  obtain ⟨row, h1, h2, h3⟩ := h
  exact .row h1 (by rw [h2, h3]; exact Same.rfl (tables_good hm) ht)

/-- All pairs lead to pairs that are there too. -/
def Closed (m : Module) (names : Bool) (old : List Old) (seen : List (Nat × UInt16)) : Prop :=
  ∀ p ∈ seen, ∃ more, inside m names old p.1 p.2 = some more ∧ ∀ q ∈ more, q ∈ seen

theorem compare_closed {old : List Old} : ∀ fuel left seen, compare m names old fuel left seen = some all →
    (∀ p ∈ seen, ∃ more, inside m names old p.1 p.2 = some more ∧ ∀ q ∈ more, q ∈ seen ∨ q ∈ left) →
    Closed m names old all ∧ ∀ q, q ∈ seen ∨ q ∈ left → q ∈ all := by
  intro fuel
  induction fuel with
  | zero =>
    intro left seen h hs
    cases left with
    | nil => cases h; exact ⟨fun p hp => by simpa using hs p hp, by simp⟩
    | cons => cases h
  | succ fuel ih =>
    intro left seen h hs
    cases left with
    | nil => cases h; exact ⟨fun p hp => by simpa using hs p hp, by simp⟩
    | cons p left =>
      simp only [compare] at h
      split at h
      · next hp =>
        obtain ⟨h1, h2⟩ := ih left seen h fun p' hp' => by
          obtain ⟨more, e, hq⟩ := hs p' hp'
          refine ⟨more, e, fun q h => ?_⟩
          rcases hq q h with h | h
          · exact .inl h
          · rcases List.mem_cons.mp h with e | h
            · exact .inl (e ▸ hp)
            · exact .inr h
        refine ⟨h1, fun q hq => h2 q ?_⟩
        rcases hq with h | h
        · exact .inl h
        · rcases List.mem_cons.mp h with e | h
          · exact .inl (e ▸ hp)
          · exact .inr h
      · split at h
        · next more e =>
          obtain ⟨h1, h2⟩ := ih _ _ h fun p' hp' => by
            rcases List.mem_cons.mp hp' with e' | hp'
            · exact ⟨more, e' ▸ e, fun q h => .inr (by simp [h])⟩
            · obtain ⟨more', e', hq⟩ := hs p' hp'
              refine ⟨more', e', fun q h => ?_⟩
              rcases hq q h with h | h
              · exact .inl (by simp [h])
              · rcases List.mem_cons.mp h with e | h
                · exact .inl (by simp [e])
                · exact .inr (by simp [h])
          refine ⟨h1, fun q hq => h2 q ?_⟩
          rcases hq with h | h
          · exact .inl (by simp [h])
          · rcases List.mem_cons.mp h with e | h
            · exact .inl (by simp [e])
            · exact .inr (by simp [h])
        · cases h

/-! ## Each shape -/

/-- The slots of the shape `n` -/
def Slots (r : Reader) (n : UInt16) (w : World) (values : List Value) : Prop :=
  ∃ shape, r.m.shapes[n.toNat]? = some shape ∧ Fits r.m w (typesOf r.m shape) values

theorem only_slot {shape : Shape} (h : (if shape.slots.size = 1 then shape.slots[0]?.bind m.ty else none) = some type) :
    shape.slots.size = 1 ∧ shape.slots[0]?.bind m.ty = some type := by
  split at h
  · next h' => exact ⟨h', h⟩
  · cases h

theorem only_types {shape : Shape} (h : (if shape.slots.size = 1 then shape.slots[0]?.bind m.ty else none) = some type) :
    typesOf m shape = [some type] := by
  obtain ⟨h1, h2⟩ := only_slot h
  rw [typesOf, one_slot h1, h2]

theorem slots_some (hm : m.check = true) {k : Nat} (h : m.shapes[k]? = some shape) : ∀ t ∈ shape.slots.toList, (m.ty t).isSome = true := by
  have := shape_good hm h
  simp only [Module.checkSaved, Bool.and_eq_true] at this
  exact fun t ht => Array.all_eq_true_iff_forall_mem.mp this.1 t (Array.mem_toList_iff.mp ht)

/-- No shape is empty. -/
theorem slots_pos (hm : m.check = true) {k : Nat} (h : m.shapes[k]? = some shape) : 0 < shape.slots.size := by
  have := shape_good hm h
  simp only [Module.checkSaved, Bool.and_eq_true] at this
  have h := this.2
  apply Nat.pos_of_ne_zero
  intro h0
  have h1 : (if shape.slots.size = 1 then shape.slots[0]?.bind m.ty else none) = none := by simp [h0]
  have h2 : shape.slots[0]? = none := by simp [h0]
  rw [h1] at h
  split at h <;> simp_all [Module.recordOf]

theorem any_some {o : Option α} {p : α → Bool} (h : o.any p = true) : ∃ x, o = some x ∧ p x = true := by
  cases o with
  | none => cases h
  | some x => exact ⟨x, rfl, h⟩

theorem item_type (hm : m.check = true) {n t : UInt16} (hs : m.slotsOf n = some slots) (hi : m.isItem t slots = true) :
    ∃ type, m.ty t = some type := by
  obtain ⟨shape, h, e⟩ := Option.map_eq_some_iff.mp hs
  subst e
  unfold Module.isItem at hi
  split at hi
  · have same := same_types hi
    have pos := slots_pos hm h
    have some := slots_some hm h
    obtain ⟨⟨l⟩, is'⟩ := shape
    cases l with
    | nil => simp at pos
    | cons u l =>
      simp only [List.map_cons, List.map_nil, List.cons.injEq] at same
      obtain ⟨type, e⟩ := Option.isSome_iff_exists.mp (some u (by simp))
      exact ⟨type, same.1.trans e⟩
  · cases h : m.ty t with
    | none => simp [h, Module.recordOf] at hi
    | some type => exact ⟨type, rfl⟩

theorem key_item {k : UInt16} {slots : Array UInt16} (h : m.sameTypes #[k] slots = true) : m.isItem k slots = true := by
  have : slots.size = 1 := by simpa using (congrArg List.length (same_types h)).symm
  simp [Module.isItem, this, h]

theorem item_good (hm : r.m.check = true) {n t : UInt16} {type : Ty} (hs : r.m.slotsOf n = some slots) (hi : r.m.isItem t slots = true)
    (ht : r.m.ty t = some type) {x : Rd (List Value)} (hx : Reads r seen w x (Slots r n)) :
    Reads r seen w (r.item t (r.isOne n) x) fun w v => Has r.m w v type := by
  refine hx.bind fun w1 values _ ⟨shape, hshape, hv⟩ => ?_
  simp only [Module.slotsOf, hshape, Option.map_some, Option.some.injEq] at hs
  subst hs
  unfold Module.isItem at hi
  have one : r.isOne n = decide (shape.slots.size = 1) := by simp [Reader.isOne, Module.slotsOf, hshape]
  rw [one]
  split at hi
  · next h1 =>
    have e := same_types hi
    rw [typesOf, ← e] at hv
    simp only [List.map_cons, List.map_nil, ht] at hv
    match values, hv with
    | [v], hv =>
      simp only [h1, decide_true]
      obtain ⟨⟨type', e', h⟩, _⟩ := hv
      cases e'
      exact .pure fun _ g => h.grow g
  · next h1 =>
    simp only [Bool.and_eq_true] at hi
    split at hi
    · next r' types hr =>
      obtain ⟨e1, e2⟩ := record_of hr
      rw [ht] at e1; cases e1
      have e := same_types hi.2
      rw [typesOf, ← e] at hv
      simp only [h1, decide_false, hr]
      exact (Reads.make hm e2 fun _ g => hv.grow g).bind fun w2 a _ h => .pure fun _ g => (row_has hm ht h).grow g
    · simp at hi

theorem put_good {types : List (Option Ty)} : ∀ (ats : List UInt8) (values slots : List Value),
    Fits m w (ats.map fun a => (types[a.toNat]?).join) values → Fits m w types slots → Fits m w types (Reader.put ats values slots)
  | [], [], _, _, h => h
  | a :: ats, v :: values, slots, ⟨⟨type, e, hv⟩, rest⟩, h => by
    refine put_good ats values _ rest (h.set fun type' h' => ?_)
    simp only [h', Option.join_some, Option.some.injEq] at e
    exact e ▸ hv

theorem parts_good {types : List (Option Ty)} {value : Nat → UInt16 → Rd (List Value)} : ∀ (ps : List (Nat × Part)) {w : World} (slots : List Value),
    (∀ p ∈ ps, ∀ w', Grows w w' → Reads r seen w' (value p.1 p.2.shape) (Slots r p.2.shape)) →
    (∀ p ∈ ps, ∀ shape, r.m.shapes[p.2.shape.toNat]? = some shape → typesOf r.m shape = p.2.slots.toList.map fun a => (types[a.toNat]?).join) →
    Fits r.m w types slots → Reads r seen w (Reader.parts value ps slots) fun w => Fits r.m w types := by
  intro ps
  induction ps with
  | nil => intro w slots _ _ h; exact .pure fun _ g => h.grow g
  | cons p ps ih =>
    intro w slots hv ht h
    refine (hv p (by simp) w Grows.rfl).bind fun w1 values g ⟨shape, hs, hf⟩ => ?_
    rw [ht p (by simp) shape hs] at hf
    exact ih _ (fun q hq w' g' => hv q (by simp [hq]) w' (g.trans g')) (fun q hq => ht q (by simp [hq])) (put_good _ _ _ hf (h.grow g))

theorem lead_good (hm : r.m.check = true) {id o : Nat} {n t record : UInt16} (hp : (o, n) ∈ seen) (hs : r.m.shapes[n.toNat]? = some shape)
    (ht : shape.slots[0]? = some t) (hty : r.m.ty t = some (.record record)) (hr : r.m.fieldsOf record = some types) :
    Reads r seen w (r.lead id o n record types) fun w v => Has r.m w v (.record record) := by
  intro s a s' g i h
  unfold Reader.lead at h
  split at h
  · cases h; exact ⟨i, Grows.rfl, .zeroRow⟩
  split at h
  · cases h
  split at h
  · next f hf =>
    split at h
    · next e =>
      cases h
      obtain ⟨_, row, shape', h1, h2, h3, h4⟩ := i.found f (List.mem_of_find?_eq_some hf)
      rw [e.2, hs] at h3; cases h3
      simp only [ht, Option.bind_some, hty, Option.some.injEq, Ty.record.injEq] at h4
      exact ⟨i, Grows.rfl, row_has hm hty ⟨row, h1, h2, h4.symm⟩⟩
    · cases h
  · obtain ⟨⟨row, s4⟩, h1, h⟩ := Option.map_eq_some_iff.mp h
    cases h
    obtain ⟨x, hx, e⟩ := Option.map_eq_some_iff.mp hr
    obtain ⟨i', g', new⟩ := Reads.make (seen := seen) (w := s.world) hm hr
      (fun _ _ => Fits.zeros fun t ht => (tables_good hm).fields hx t (by rw [e]; exact Array.mem_toList_iff.mp ht)) s row s4 Grows.rfl i h1
    refine ⟨⟨i'.world, fun f hf => ?_⟩, g', row_has hm hty new⟩
    rcases List.mem_append.mp hf with hf | hf
    · exact i'.found f hf
    · cases List.mem_singleton.mp hf
      obtain ⟨x, h1, h2, h3⟩ := new
      exact ⟨hp, x, shape, h1, h2, hs, by simp [ht, hty, h3]⟩

theorem toMap_good {items : List (Value × Value)} {k v : UInt16} (h : Reader.toMap items = some xs)
    (hi : ∀ x ∈ items, (∀ type, m.ty k = some type → Has m w x.1 type) ∧ ∀ type, m.ty v = some type → Has m w x.2 type) :
    Has m w (.map xs) (.map k v) := by
  have all : ∀ (items : List (Value × Value)) (start : Array (Key × Value)),
      (∀ x ∈ items, (∀ type, m.ty k = some type → Has m w x.1 type) ∧ ∀ type, m.ty v = some type → Has m w x.2 type) →
      (∀ x ∈ start, (∀ type, m.ty k = some type → Has m w x.1.value type) ∧ ∀ type, m.ty v = some type → Has m w x.2 type) →
      ∀ xs, items.foldlM (init := start) (fun xs (k, v) => k.key?.bind fun k => if xs.any (·.1 = k) then none else some (xs.push (k, v))) = some xs →
      ∀ x ∈ xs, (∀ type, m.ty k = some type → Has m w x.1.value type) ∧ ∀ type, m.ty v = some type → Has m w x.2 type := by
    intro items
    induction items with
    | nil => intro start _ hs xs h; cases h; exact hs
    | cons one items ih =>
      intro start hi hs xs h
      simp only [List.foldlM_cons, bind, Option.bind_eq_some_iff] at h
      obtain ⟨start', ⟨key, hk, e⟩, h⟩ := h
      split at e
      · cases e
      cases e
      refine ih _ (fun x hx => hi x (by simp [hx])) (fun x hx => ?_) xs h
      have new : (∀ type, m.ty k = some type → Has m w key.value type) ∧ ∀ type, m.ty v = some type → Has m w one.2 type := by
        obtain ⟨h1, h2⟩ := hi one (by simp)
        refine ⟨?_, h2⟩
        have e : key.value = one.1 := by
          cases h' : one.1 <;> rw [h'] at hk <;> simp only [Value.key?] at hk <;> cases hk <;> rfl
        rw [e]; exact h1
      rcases Array.mem_push.mp hx with hx | e
      · exact hs x hx
      · subst e; exact new
  have := all items #[] hi (by simp) xs h
  exact .map (fun key hk x hx => (this x hx).1 key hk) fun value hv x hx => (this x hx).2 value hv

/-- What the check says about an enum: its slots, which may be in a record that nobody sees, and where its cases have their values -/
theorem enum_good (hm : m.check = true) {k : Nat} (h : m.shapes[k]? = some shape) {name : String} (hi : shape.is = .enum name error cases) :
    ∃ slots, ((m.recordOf (shape.slots[0]?.bind m.ty)).map (·.2)).getD shape.slots = slots ∧
      (∀ record types, m.recordOf (shape.slots[0]?.bind m.ty) = some (record, types) →
        slots = types ∧ typesOf m shape = [some (.record record)] ∧ ∃ t, m.ty t = some (.record record)) ∧
      (m.recordOf (shape.slots[0]?.bind m.ty) = none → slots = shape.slots) ∧
      (∀ t ∈ slots.toList, (m.ty t).isSome = true) ∧ slots[0]?.bind m.ty = some .int ∧
      (error = true → ∃ t, slots[1]?.bind m.ty = some (.opt t) ∧ m.ty t = some .text) ∧
      ∀ case ∈ cases, ∀ part ∈ case.values, ∀ inner, m.shapes[part.shape.toNat]? = some inner →
        typesOf m inner = part.slots.toList.map fun a => ((slots.toList.map m.ty)[a.toNat]?).join := by
  have all := slots_some hm h
  have hc := shape_good hm h
  simp only [Module.checkSaved, hi, Bool.and_eq_true] at hc
  obtain ⟨_, hc⟩ := hc
  -- The rest is the same for both, once the slots are known.
  have rest : ∀ slots : Array UInt16,
      (((slots[0]?.bind m.ty) == some .int) = true ∧ (!error || (match slots[1]?.bind m.ty with
        | some (.opt t) => m.ty t == some .text
        | _ => false)) = true) ∧ apart (cases.map (·.name)) = true →
      cases.all (m.checkCase slots (if error then 2 else 1)) = true →
      slots[0]?.bind m.ty = some .int ∧ (error = true → ∃ t, slots[1]?.bind m.ty = some (.opt t) ∧ m.ty t = some .text) ∧
      ∀ case ∈ cases, ∀ part ∈ case.values, ∀ inner, m.shapes[part.shape.toNat]? = some inner →
        typesOf m inner = part.slots.toList.map fun a => ((slots.toList.map m.ty)[a.toNat]?).join := by
    intro slots h1 h2
    refine ⟨by simpa using h1.1.1, fun he => ?_, fun case hcase part hpart inner hin => ?_⟩
    · have := h1.1.2
      simp only [he, Bool.not_true, Bool.false_or] at this
      split at this
      · next t e => exact ⟨t, e, by simpa using this⟩
      · cases this
    · have := Array.all_eq_true_iff_forall_mem.mp h2 case hcase
      simp only [Module.checkCase, Bool.and_eq_true] at this
      have := Array.all_eq_true_iff_forall_mem.mp this.1 part hpart
      simp only [Bool.and_eq_true, Module.slotsOf, hin, Option.map_some, Option.any_some] at this
      rw [typesOf, ← same_types this.2]
      simp only [Array.toList_map, List.map_map]
      refine List.map_congr_left fun a ha => ?_
      have hlt := Array.all_eq_true_iff_forall_mem.mp this.1 a (Array.mem_toList_iff.mp ha)
      simp only [Bool.and_eq_true, decide_eq_true_eq] at hlt
      simp [Array.getD, hlt.2]
  split at hc
  · next r' types hr =>
    obtain ⟨e1, e2⟩ := record_of hr
    obtain ⟨h1, h2⟩ := only_slot e1
    have hr' : m.recordOf (shape.slots[0]?.bind m.ty) = some (r', types) := by rw [h2]; simp [Module.recordOf, e2]
    obtain ⟨x, hx, e⟩ := Option.map_eq_some_iff.mp e2
    obtain ⟨t, _, ht⟩ := Option.bind_eq_some_iff.mp h2
    refine ⟨types, by simp [hr'], fun record types' h => ?_, fun h => ?_, fun t ht => ?_, rest types hc.1 hc.2⟩
    · rw [hr'] at h; cases h; exact ⟨rfl, only_types e1, t, ht⟩
    · rw [hr'] at h; cases h
    · exact (tables_good hm).fields hx t (by rw [e]; exact Array.mem_toList_iff.mp ht)
  · have := rest shape.slots hc.1 hc.2
    have hr' : m.recordOf (shape.slots[0]?.bind m.ty) = none := by rw [this.1]; rfl
    exact ⟨shape.slots, by simp [hr'], fun _ _ h => (by rw [hr'] at h; cases h), fun _ => rfl, all, this⟩

theorem zip_mem {a : List α} {b : List β} {f : β → γ} : ∀ {p}, p ∈ a.zip b → (p.1, f p.2) ∈ a.zip (b.map f) := by
  intro p hp
  rw [List.zip_map_right]
  exact List.mem_map.mpr ⟨p, hp, rfl⟩

/-- **What is read for a shape has the types of its slots.** -/
theorem value_good (hm : r.m.check = true) (hc : Closed r.m named r.old seen) : ∀ fuel {w : World} {o n}, (o, n) ∈ seen →
    Reads r seen w (r.value fuel o n) (Slots r n) := by
  intro fuel
  induction fuel with
  | zero => intro w o n _; exact .fail
  | succ fuel ih =>
    intro w o n hp
    obtain ⟨more, hin, hmore⟩ := hc _ hp
    unfold inside at hin
    simp only at hin
    split at hin
    case h_2 => cases hin
    next is shape ho hs =>
    have good := shape_good hm hs
    simp only [Module.checkSaved, Bool.and_eq_true] at good
    obtain ⟨_, good⟩ := good
    have give : ∀ {w values}, Fits r.m w (typesOf r.m shape) values → Slots r n w values := fun h => ⟨shape, hs, h⟩
    simp only [Reader.value, ho, hs]
    split at hin
    · -- Plain
      next kind name now hi =>
      split at hin
      · next h =>
        simp only [hi] at good ⊢
        have e : ∃ type, (if shape.slots.size = 1 then shape.slots[0]?.bind r.m.ty else none) = some type := by
          split at good <;> first | exact ⟨_, by assumption⟩ | cases good
        obtain ⟨type, e⟩ := e
        have ht : type = kindTy kind := by
          have := (only_slot e).2
          obtain ⟨t, h1, h2⟩ := Option.bind_eq_some_iff.mp this
          have h3 := h.1
          simp only [Array.getD_eq_getD_getElem?, h1, Option.getD_some, h2, Option.some.injEq] at h3
          exact h3
        subst ht
        refine (Reads.lift (P := fun v => ∀ w, Has r.m w v (kindTy kind)) fun _ _ _ h _ => plain_has kind h).bind fun w1 v _ h => .pure fun w2 _ => give ?_
        rw [only_types e]; exact .one (h _)
      · cases hin
    · -- List
      next a b hi =>
      cases hin
      simp only [hi] at good ⊢
      split at good
      · next t e =>
        obtain ⟨slots, h1, h2⟩ := any_some good
        simp only [(only_slot e).2]
        obtain ⟨type, ht⟩ := item_type hm h1 h2
        refine (Reads.lift (P := fun _ => True) fun _ _ _ _ => trivial).bind fun w1 count _ _ =>
          (Reads.times (P := fun w v => Has r.m w v type) (fun w' _ => item_good hm h1 h2 ht (ih (hmore _ (by simp)))) (fun _ _ _ g h => h.grow g) count).bind
            fun w2 items _ h => .pure fun w3 g => give ?_
        rw [only_types e]
        refine .one (.list fun item hitem x hx => ?_)
        rw [ht] at hitem; cases hitem
        exact (h x (by simpa using hx)).grow g
      · cases good
    · -- Maybe
      next a b hi =>
      cases hin
      simp only [hi] at good ⊢
      obtain ⟨slots, h1, h2⟩ := any_some good
      obtain ⟨inner, hinner, e⟩ := Option.map_eq_some_iff.mp h1
      subst e
      refine (Reads.lift (P := fun _ => True) fun _ _ _ _ => trivial).bind fun w1 there _ _ => ?_
      split at h2
      · next h3 =>
        split at h2
        · next t e =>
          have same := same_types h2
          simp only [(only_slot e).1, ite_true]
          split
          · refine (ih (hmore _ (by simp))).bind fun w2 values _ ⟨shape', hs', h⟩ => .pure fun w3 g => give ?_
            rw [hinner] at hs'; cases hs'
            rw [only_types e]
            rw [typesOf, ← same] at h
            match values, h with
            | [v], ⟨⟨type, e, h⟩, _⟩ =>
              refine .one (.some fun value hv => ?_)
              rw [hv] at e; cases e; exact h.grow g
          · exact .pure fun _ _ => give (by rw [only_types e]; exact .one .nil)
        · cases h2
      · simp only [Bool.and_eq_true, beq_iff_eq] at h2
        have same := same_types h2.2
        have pos := slots_pos hm hinner
        have size : shape.slots.size ≠ 1 := fun h => by
          have := congrArg List.length same
          simp [h] at this
          simp [← this] at pos
        have split' : typesOf r.m shape = some .bool :: typesOf r.m inner := by
          rw [typesOf, typesOf, ← same, ← h2.1]
          have pos := slots_pos hm hs
          obtain ⟨⟨l⟩, is'⟩ := shape
          cases l with
          | nil => simp at pos
          | cons t l => simp
        simp only [size, ite_false]
        split
        · refine (ih (hmore _ (by simp))).bind fun w2 values _ ⟨shape', hs', h⟩ => .pure fun w3 g => give ?_
          rw [hinner] at hs'; cases hs'
          rw [split']; exact ⟨⟨_, rfl, .bool⟩, h.grow g⟩
        · refine .pure fun w3 _ => give ?_
          have : typesOf r.m shape = some .bool :: (shape.slots.toList.drop 1).map r.m.ty := by
            rw [split', typesOf, ← same]; simp [List.take_of_length_le]
          rw [this]
          exact ⟨⟨_, rfl, .bool⟩, Fits.zeros fun t ht => slots_some hm hs t (List.mem_of_mem_drop ht)⟩
    · -- Map
      next k a k' b hi =>
      cases hin
      simp only [hi] at good ⊢
      split at good
      · next kt t e =>
        simp only [Bool.and_eq_true] at good
        obtain ⟨keys, h1, h2⟩ := any_some good.1
        obtain ⟨slots, h3, h4⟩ := any_some good.2
        obtain ⟨key, hk⟩ := item_type hm h1 (key_item h2)
        obtain ⟨type, ht⟩ := item_type hm h3 h4
        simp only [(only_slot e).2]
        refine (Reads.lift (P := fun _ => True) fun _ _ _ _ => trivial).bind fun w1 count _ _ =>
          (Reads.times (P := fun w (v : Value × Value) => Has r.m w v.1 key ∧ Has r.m w v.2 type)
            (fun w' _ => (item_good hm h1 (key_item h2) hk (ih (hmore _ (by simp)))).bind fun w2 a _ ha =>
              (item_good hm h3 h4 ht (ih (hmore _ (by simp)))).bind fun w3 b g hb => .pure fun w4 g' => ⟨ha.grow (g.trans g'), hb.grow g'⟩)
            (fun _ _ _ g h => ⟨h.1.grow g, h.2.grow g⟩) count).bind fun w2 items _ h => ?_
        split
        · next xs hx =>
          refine .pure fun w3 g => give ?_
          rw [only_types e]
          exact .one ((toMap_good hx fun x hx => ⟨fun _ h' => by rw [hk] at h'; cases h'; exact (h x hx).1,
            fun _ h' => by rw [ht] at h'; cases h'; exact (h x hx).2⟩).grow g)
        · exact .fail
      · cases good
    · -- Record
      next name fields now new hi =>
      simp only [hi] at good ⊢
      split at good
      · next record types hr =>
        obtain ⟨e1, e2⟩ := record_of hr
        obtain ⟨t, ht, hty⟩ := Option.bind_eq_some_iff.mp (only_slot e1).2
        simp only [(only_slot e1).2, e2]
        refine (Reads.lift (P := fun _ => True) fun _ _ _ _ => trivial).bind fun w1 id _ _ =>
          (lead_good hm hp hs ht hty e2).bind fun w2 v _ h => .pure fun w3 g => give ?_
        rw [only_types e1]; exact .one (h.grow g)
      · cases good
    · -- Enum
      next name error cases now canFail new hi =>
      split at hin
      case isFalse => cases hin
      next h =>
      cases hin
      simp only [hi] at good ⊢
      clear good
      obtain ⟨slots, e, held, free, some, int, said, where_⟩ := enum_good hm hs hi
      simp only [e]
      refine (Reads.lift (P := fun _ => True) fun _ _ _ _ => trivial).bind fun w1 place _ _ =>
        (Reads.lift (P := fun _ => True) fun _ _ _ _ => trivial).bind fun w2 text _ _ => ?_
      have zeros : Fits r.m w2 (slots.toList.map r.m.ty) ((slots.toList.map r.m.zero).set 0 (.int (Int64.ofNat place))) :=
        (Fits.zeros some).set fun type ht => by
          have : (slots.toList.map r.m.ty)[0]? = slots[0]?.map r.m.ty := by simp
          rw [this] at ht
          obtain ⟨t, h1, h2⟩ := Option.map_eq_some_iff.mp ht
          rw [h1, Option.bind_some, h2] at int
          cases int; exact .int
      have start : ∀ c, (c = true → ∃ t, slots[1]?.bind r.m.ty = .some (.opt t) ∧ r.m.ty t = .some .text) →
          Fits r.m w2 (slots.toList.map r.m.ty) (match c, text with
          | true, .some said => ((slots.toList.map r.m.zero).set 0 (.int (Int64.ofNat place))).set 1 (.some (.text said))
          | _, _ => (slots.toList.map r.m.zero).set 0 (.int (Int64.ofNat place))) := by
        intro c said
        split
        · refine zeros.set fun type ht => ?_
          obtain ⟨u, h1, h2⟩ := said rfl
          have : (slots.toList.map r.m.ty)[1]? = slots[1]?.map r.m.ty := by simp
          rw [this] at ht
          obtain ⟨t, h3, h4⟩ := Option.map_eq_some_iff.mp ht
          rw [h3, Option.bind_some, h4] at h1
          cases h1
          exact .some fun value hv => by rw [h2] at hv; cases hv; exact .text
        · exact zeros
      split
      · next a b ha hb =>
        have both : (a, b) ∈ cases.zip new.toList :=
          List.mem_of_getElem? (i := place) (by simp [List.getElem?_zip_eq_some, ha, hb])
        refine (parts_good (a.2.zip b.values.toList) _ (fun p hp w' _ => ih (hmore _ (List.mem_flatMap.mpr ⟨_, both, zip_mem hp⟩)))
          (fun p hp inner hin => where_ b (Array.mem_of_getElem? hb) p.2 (Array.mem_toList_iff.mp (List.of_mem_zip hp).2) inner hin) (start _ said)).bind
          fun w3 values _ hv => ?_
        split
        · next record types hr =>
          obtain ⟨h1, h2, t, ht⟩ := held record _ hr
          subst h1
          refine (Reads.make hm (record_of hr).2 fun _ g => hv.grow g).bind fun w4 row _ h => .pure fun w5 g => give ?_
          rw [h2]; exact .one ((row_has hm ht h).grow g)
        · next hr => exact .pure fun w4 g => give (by have := free hr; subst this; exact hv.grow g)
      · exact .fail
    · cases hin

/-! ## Records -/

/-- What the function of a missing field gave has the types that it promises. `results_good` says so for every run. -/
def Defaults (m : Module) (w : World) (defaults : Nat → Option (Array Value)) : Prop :=
  ∀ (k : Nat) f values, m.funcs[k]? = some f → defaults k = some values → Results m w f.results values

theorem each_good (hm : r.m.check = true) (hc : Closed r.m named r.old seen) {to : Nat → Option Field} : ∀ (fields : List (ByteArray × Nat)) (at_ : Nat) {w : World},
    (∀ (i : Nat) one f, fields[i]? = some one → to (at_ + i) = some f → (one.2, f.shape) ∈ seen) →
    Reads r seen w (r.eachField fuel to fields at_) fun w got =>
      ∀ (i : Nat) values, got[i]? = some (some values) → ∃ f, to (at_ + i) = some f ∧ Slots r f.shape w values := by
  intro fields
  induction fields with
  | nil => intro at_ w _; exact .pure fun _ _ i values h => by simp at h
  | cons one fields ih =>
    intro at_ w h
    have first : Reads r seen w (r.oneField fuel one.2 (to at_)) fun w got =>
        ∀ values, got = some values → ∃ f, to at_ = some f ∧ Slots r f.shape w values := by
      unfold Reader.oneField
      split
      · next f hf => exact .map ((value_good hm hc fuel (h 0 one f rfl hf)).imp fun _ _ _ hv _ e => by cases e; exact ⟨f, hf, hv⟩)
      · exact .map ((Reads.lift (P := fun _ => True) fun _ _ _ _ => trivial).imp fun _ _ _ _ _ e => by cases e)
    unfold Reader.eachField
    refine first.bind fun w1 a _ ha => ?_
    refine (ih (at_ + 1) fun i one f h1 h2 => h (i + 1) one f (by simpa using h1) (by rw [← h2]; congr 1; omega)).bind
      fun w2 rest g hr => .pure fun w3 g' => ?_
    intro i values hi
    cases i with
    | zero =>
      simp only [List.getElem?_cons_zero, Option.some.injEq] at hi
      obtain ⟨f, hf, shape, hs, hv⟩ := ha values hi
      exact ⟨f, hf, shape, hs, hv.grow (g.trans g')⟩
    | succ i =>
      obtain ⟨f, hf, shape, hs, hv⟩ := hr i values (by simpa using hi)
      exact ⟨f, by rw [← hf]; congr 1; omega, shape, hs, hv.grow g'⟩

theorem same_name {f g : Field} : ∀ {new : List Field}, (new.map (·.name)).Nodup → f ∈ new → g ∈ new → f.name = g.name → f = g
  | [], _, hf, _, _ => by cases hf
  | a :: new, hn, hf, hg, e => by
    simp only [List.map_cons, List.nodup_cons, List.mem_map, not_exists, not_and] at hn
    rcases List.mem_cons.mp hf with hf | hf <;> rcases List.mem_cons.mp hg with hg | hg
    · rw [hf, hg]
    · exact absurd (hf ▸ e.symm) (hn.1 g hg)
    · exact absurd (hg ▸ e) (hn.1 f hf)
    · exact same_name hn.2 hf hg e

/-- The names of fields are apart, so each place in the file goes to the field that asks for it. -/
theorem target_own {new : List Field} (hn : (new.map (·.name)).Nodup) {fields : List (ByteArray × Nat)} {f : Field} (hf : f ∈ new)
    (h : find fields f = some at_) : Reader.target fields new at_ = some f := by
  unfold Reader.target
  cases h' : new.find? fun f => find fields f = some at_ with
  | none => simpa [h] using List.find?_eq_none.mp h' f hf
  | some g =>
    have hg := List.mem_of_find?_eq_some h'
    have e : find fields g = some at_ := by simpa using List.find?_some h'
    obtain ⟨h1, h2, _⟩ := List.findIdx?_eq_some_iff_getElem.mp h
    obtain ⟨_, h3, _⟩ := List.findIdx?_eq_some_iff_getElem.mp e
    simp only [decide_eq_true_eq] at h2 h3
    have names : f.name = g.name := String.toByteArray_inj.mp (h2.symm.trans h3)
    rw [same_name hn hf hg names]

theorem Fits.flat {types : Field → List (Option Ty)} {give : Field → Option (List Value)} : ∀ (new : List Field) {values},
    (∀ f ∈ new, ∀ values, give f = some values → Fits m w (types f) values) → new.mapM give = some values →
    Fits m w (new.flatMap types) values.flatten := by
  intro new
  induction new with
  | nil => intro values _ h; simp at h; subst h; trivial
  | cons f new ih =>
    intro values hg h
    simp only [List.mapM_cons, bind, Option.bind_eq_some_iff, pure, Option.some.injEq] at h
    obtain ⟨a, h1, b, h2, e⟩ := h
    subst e
    exact (hg f (by simp) a h1).append (ih (fun f hf => hg f (by simp [hf])) h2)

theorem fields_good (hm : r.m.check = true) (hc : Closed r.m named r.old seen) (hd : ∀ w', Grows w w' → Defaults r.m w' r.defaults) (hp : (o, n) ∈ seen)
    (hs : r.m.shapes[n.toNat]? = some shape) (ht : shape.slots[0]?.bind r.m.ty = some (.record record)) :
    Reads r seen w (r.fields fuel o n) fun w values => ∃ types, r.m.fieldsOf record = some types ∧ Fits r.m w (types.toList.map r.m.ty) values := by
  obtain ⟨more, hin, hmore⟩ := hc _ hp
  have good := shape_good hm hs
  simp only [Module.checkSaved, Bool.and_eq_true] at good
  obtain ⟨_, good⟩ := good
  simp only [Reader.fields, hs]
  split
  case h_2 => exact .fail
  next name fields now new ho hi =>
  simp only [inside, ho, hs, hi] at hin good
  split at good
  case h_2 => cases good
  next record' types hr =>
  obtain ⟨e1, e2⟩ := record_of hr
  rw [(only_slot e1).2] at ht; cases ht
  split at hin
  case isFalse => cases hin
  cases hin
  simp only [Bool.and_eq_true] at good
  obtain ⟨⟨checked, names⟩, same⟩ := good
  have names : (new.toList.map (·.name)).Nodup := by simpa using apart_nodup names
  refine (each_good hm hc fields 0 fun i one f h1 h2 => hmore _ ?_).bind fun w1 got g hgot => ?_
  · have hf := List.mem_of_find?_eq_some h2
    have e : find fields f = some (0 + i) := by simpa using List.find?_some h2
    rw [Nat.zero_add] at e
    exact List.mem_filterMap.mpr ⟨f, hf, by simp [e, h1]⟩
  split
  · next values hv =>
    refine .pure fun w2 g2 => ⟨types, e2, ?_⟩
    have : types.toList.map r.m.ty = new.toList.flatMap fun f => ((r.m.slotsOf f.shape).getD #[]).toList.map r.m.ty := by
      rw [same_types same]; simp [List.map_flatMap]
    rw [this]
    refine Fits.flat _ (fun f hf values h => ?_) hv
    unfold Reader.fieldOf at h
    split at h
    · next at_ e =>
      obtain ⟨f', h1, shape', h2, h3⟩ := hgot at_ values (by simpa [Option.join_eq_some_iff] using h)
      rw [Nat.zero_add, target_own names hf e] at h1; cases h1
      simp only [Module.slotsOf, h2, Option.map_some, Option.getD_some]
      exact h3.grow g2
    · have := Array.all_eq_true_iff_forall_mem.mp checked f (Array.mem_toList_iff.mp hf)
      obtain ⟨slots, h1, h2⟩ := any_some this
      obtain ⟨k, hk, h⟩ := Option.bind_eq_some_iff.mp h
      obtain ⟨given, h3, e⟩ := Option.map_eq_some_iff.mp h
      subst e
      simp only [hk] at h2
      obtain ⟨func, h4, h5⟩ := any_some h2
      simp only [Bool.and_eq_true] at h5
      simp only [h1, Option.getD_some, ← same_types h5.2]
      exact Fits.of_results (hd w2 (g.trans g2) _ _ _ h4 h3)
  · exact .fail

theorem whole_good {x : Rd α} (h : Reads r seen w x P) : Reads r seen w (Reader.whole bytes x) P := by
  intro s a s' g i e
  obtain ⟨⟨b, s2⟩, h2, h4⟩ := Option.bind_eq_some_iff.mp e
  dsimp only at h4
  split at h4
  · cases h4; exact h { s with bytes } _ _ g ⟨i.world, i.found⟩ h2
  · cases h4

theorem fill_good (h : WorldGood w) (hrow : w.rows[n]? = some row) (ht : row.mod.fieldsOf row.record = some types)
    (hf : Fits row.mod w (types.toList.map row.mod.ty) values) : WorldGood (Reader.fill w n values) ∧ Grows w (Reader.fill w n values) := by
  have g : Grows w (Reader.fill w n values) := by
    refine ⟨fun j old h => ?_, Grows.rfl.scopes, Grows.rfl.known⟩
    by_cases e : n = j
    · exact ⟨{ old with fields := values.toArray }, by simp [Reader.fill, Array.getElem?_modify, e, h], rfl, rfl⟩
    · exact ⟨old, by simp [Reader.fill, Array.getElem?_modify, e, h], rfl, rfl⟩
  refine ⟨h.change g (fun j new hj => ?_) (fun _ _ _ h => .inl h) (fun _ _ h => .inl h) (fun _ _ _ h => .inl h) fun _ h => .inl h, g⟩
  simp only [Reader.fill, Array.getElem?_modify] at hj
  split at hj
  · next e =>
    subst e
    simp only [hrow, Option.map_some, Option.some.injEq] at hj
    subst hj
    exact .inr ⟨(h.rows _ _ hrow).1, types, ht, hf.fields.grow g⟩
  · exact .inl hj

theorem records_good (hm : r.m.check = true) (hc : Closed r.m named r.old seen) : ∀ fuel at_ {w : World}, (∀ w', Grows w w' → Defaults r.m w' r.defaults) →
    Reads r seen w (r.records fuel at_) fun _ _ => True := by
  intro fuel
  induction fuel with
  | zero => intro at_ w _; exact .fail
  | succ fuel ih =>
    intro at_ w hd s a s' g i h
    simp only [Reader.records] at h
    split at h
    · cases h; exact ⟨i, Grows.rfl, trivial⟩
    · next f hf =>
      obtain ⟨hp, row, shape, h1, h2, h3, h4⟩ := i.found f (List.mem_of_getElem? hf)
      obtain ⟨entry, _, h⟩ := Option.bind_eq_some_iff.mp h
      obtain ⟨⟨values, s2⟩, h5, h⟩ := Option.bind_eq_some_iff.mp h
      · obtain ⟨i2, g2, types, h7, h8⟩ := whole_good (fields_good hm hc (fun w' g' => hd w' (g.trans g')) hp h3 h4) s values s2 Grows.rfl i h5
        obtain ⟨row', h1', e, e'⟩ := g2.rows _ _ h1
        have hmod : row'.mod = r.m := e.trans h2
        obtain ⟨good, g3⟩ := fill_good i2.world h1' (by rw [hmod, e']; exact h7) (by rw [hmod]; exact h8)
        have i3 : Inv r seen { s2 with world := Reader.fill s2.world f.row values } := ⟨good, fun f hf => by
          obtain ⟨h1, x, y, h2, h3, h4, h5⟩ := i2.found f hf
          obtain ⟨x', h2', e, e'⟩ := g3.rows _ _ h2
          exact ⟨h1, x', y, h2', e.trans h3, h4, by rw [e']; exact h5⟩⟩
        obtain ⟨i4, g4, _⟩ := ih (at_ + 1) (w := s.world) (fun w' g' => hd w' (g.trans g')) _ a s' (g2.trans g3) i3 h
        exact ⟨i4, g2.trans (g3.trans g4), trivial⟩

/-! ## All of it -/

/-- **Reading what an older release saved never gives a value of a wrong type.** It holds for any bytes, also those that no release ever wrote. -/
theorem saved_good (hm : m.check = true) (hw : WorldGood w) (hd : Defaults m w defaults)
    (h : read m names root entries defaults w fuel = some (values, s)) :
    WorldGood s.world ∧ Grows w s.world ∧ ∃ shape, m.shapes[root.toNat]? = some shape ∧ Results m s.world shape.slots values := by
  have hd : ∀ w', Grows w w' → Defaults m w' defaults := fun _ g k f values h1 h2 => (hd k f values h1 h2).grow g
  unfold read at h
  obtain ⟨⟨old, bytes⟩, _, h⟩ := Option.bind_eq_some_iff.mp h
  obtain ⟨seen, hseen, h⟩ := Option.bind_eq_some_iff.mp h
  obtain ⟨⟨given, s⟩, h1, h⟩ := Option.bind_eq_some_iff.mp h
  obtain ⟨⟨_, s'⟩, h2, h⟩ := Option.bind_eq_some_iff.mp h
  simp only [pure, Option.some.injEq, Prod.mk.injEq] at h
  obtain ⟨e1, e2⟩ := h
  subst e1 e2
  obtain ⟨hc, all⟩ := compare_closed _ _ _ hseen (by simp)
  obtain ⟨i1, g1, shape, hs, hv⟩ := whole_good (value_good (r := { m, old, entries, defaults }) (seen := seen) hm hc fuel (all _ (.inr (by simp))))
    { bytes, world := w } given s Grows.rfl ⟨hw, by simp⟩ h1
  have all := records_good (r := { m, old, entries, defaults }) hm hc fuel 0 (w := s.world) fun w' g => hd w' (g1.trans g)
  obtain ⟨i2, g2, _⟩ := all s _ s' Grows.rfl i1 h2
  exact ⟨i2.world, g1.trans g2, shape, hs, (hv.grow g2).results⟩

/-- So the state that it was saved for can hold it, and every version that shares that state can read it (`state_read`). -/
theorem state_good (hm : m.check = true) (hw : WorldGood w) (hd : Defaults m w defaults) (hp : PlacesGood m w places)
    (hk : m.stateAt k = some (state, types)) (hg : places[k]? = some g) (hs : state.saved = some root)
    (h : read m names root entries defaults w fuel = some (values, s)) : WorldGood s.world ∧ StateFits s.world g values := by
  obtain ⟨h1, h2, shape, h3, h4⟩ := saved_good hm hw hd h
  refine ⟨h1, state_write (hp.grow h2) hk hg ?_⟩
  obtain ⟨x, hx, h⟩ := Option.bind_eq_some_iff.mp hk
  obtain ⟨types', hh, e⟩ := Option.map_eq_some_iff.mp h
  cases e
  obtain ⟨f, hf, e⟩ := Option.map_eq_some_iff.mp hh
  subst e
  have hm' := hm
  simp only [Module.check, Module.checkTables, Bool.and_eq_true] at hm'
  have hc := Array.all_eq_true_iff_forall_mem.mp hm'.1.1.2.1.1.1.1.1.2 _ (Array.mem_of_getElem? hx)
  simp only [Module.checkState, Bool.and_eq_true, hf, Option.any_some, hs, Option.all_some, Module.slotsOf, h3, Option.map_some] at hc
  have same := same_types hc.2.2.2
  have := Fits.of_results h4
  rw [← same] at this
  simpa using this.results

end Drip.Saved
