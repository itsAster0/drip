import Drip.Check

/-! When types, states and kinds of scopes of two versions are the same: they look the same all the way down. A record can lead
back to itself, so this goes by a relation between the records of both that holds for their fields again. -/

namespace Drip

/-- What a kind of scope is in every version: its name, whether many can be open, and the types of its key, then the same for the
kinds around it. -/
abbrev Path := List ((String × Bool) × Array (Option Ty))

/-- The app is `[]`. -/
def Module.path (m : Module) (kind : Nat) : Option Path :=
  if kind = 0 then some [] else match m.scopes[kind - 1]? with
    | none => none
    | some s =>
      if s.parent.toNat < kind then (m.path s.parent.toNat).map (((s.name, s.many), s.key.map m.ty) :: ·) else none
termination_by kind

/-! ## What it means -/

/-- Two types look the same, when records are the same that `R` says are. -/
inductive Alike (A B : Module) (R : UInt16 → UInt16 → Prop) : Ty → Ty → Prop where
  | int : Alike A B R .int .int
  | num : Alike A B R .num .num
  | bool : Alike A B R .bool .bool
  | text : Alike A B R .text .text
  | list : A.ty t = some x → B.ty u = some y → Alike A B R x y → Alike A B R (.list t) (.list u)
  | map : A.ty k = some a → B.ty l = some b → Alike A B R a b → A.ty t = some x → B.ty u = some y → Alike A B R x y →
      Alike A B R (.map k t) (.map l u)
  | record : R r s → Alike A B R (.record r) (.record s)
  | opt : A.ty t = some x → B.ty u = some y → Alike A B R x y → Alike A B R (.opt t) (.opt u)
  | scope : A.path k.toNat = some p → B.path l.toNat = some p → Alike A B R (.scope k) (.scope l)

/-- Records with the same name, and fields that look the same -/
def AlikeRecords (A B : Module) (R : UInt16 → UInt16 → Prop) (r s : UInt16) : Prop :=
  ∃ x y, A.records[r.toNat]? = some x ∧ B.records[s.toNat]? = some y ∧ x.name = y.name ∧
    x.fields.size = y.fields.size ∧ ∀ (j : Nat) t u, x.fields[j]? = some t → y.fields[j]? = some u →
      ∃ a b, A.ty t = some a ∧ B.ty u = some b ∧ Alike A B R a b

/-- Type `a` of version A is type `b` of version B. -/
def Same (A B : Module) (a b : Ty) : Prop :=
  ∃ R : UInt16 → UInt16 → Prop, (∀ r s, R r s → AlikeRecords A B R r s) ∧ Alike A B R a b

theorem Alike.imp (h : Alike A B R a b) (hr : ∀ r s, R r s → S r s) : Alike A B S a b := by
  induction h with
  | int => exact .int
  | num => exact .num
  | bool => exact .bool
  | text => exact .text
  | list h1 h2 _ ih => exact .list h1 h2 ih
  | map h1 h2 _ h3 h4 _ ih ih' => exact .map h1 h2 ih h3 h4 ih'
  | record h => exact .record (hr _ _ h)
  | opt h1 h2 _ ih => exact .opt h1 h2 ih
  | scope h1 h2 => exact .scope h1 h2

theorem Alike.symm (h : Alike A B R a b) : Alike B A (fun r s => R s r) b a := by
  induction h with
  | int => exact .int
  | num => exact .num
  | bool => exact .bool
  | text => exact .text
  | list h1 h2 _ ih => exact .list h2 h1 ih
  | map h1 h2 _ h3 h4 _ ih ih' => exact .map h2 h1 ih h4 h3 ih'
  | record h => exact .record h
  | opt h1 h2 _ ih => exact .opt h2 h1 ih
  | scope h1 h2 => exact .scope h2 h1

theorem Alike.trans (h : Alike A B R a b) (h' : Alike B C S b c) : Alike A C (fun r t => ∃ s, R r s ∧ S s t) a c := by
  induction h generalizing c with
  | int => cases h'; exact .int
  | num => cases h'; exact .num
  | bool => cases h'; exact .bool
  | text => cases h'; exact .text
  | list h1 h2 _ ih =>
    cases h' with
    | list h3 h4 h => rw [h2] at h3; cases h3; exact .list h1 h4 (ih h)
  | map h1 h2 _ h3 h4 _ ih ih' =>
    cases h' with
    | map h5 h6 h h7 h8 h' =>
      rw [h2] at h5; cases h5; rw [h4] at h7; cases h7
      exact .map h1 h6 (ih h) h3 h8 (ih' h')
  | record h => cases h' with | record h' => exact .record ⟨_, h, h'⟩
  | opt h1 h2 _ ih =>
    cases h' with
    | opt h3 h4 h => rw [h2] at h3; cases h3; exact .opt h1 h4 (ih h)
  | scope h1 h2 => cases h' with | scope h3 h4 => rw [h2] at h3; cases h3; exact .scope h1 h4

theorem Same.symm (h : Same A B a b) : Same B A b a := by
  obtain ⟨R, hr, h⟩ := h
  refine ⟨fun r s => R s r, fun r s hs => ?_, h.symm⟩
  obtain ⟨x, y, hx, hy, hn, hsize, hf⟩ := hr s r hs
  refine ⟨y, x, hy, hx, hn.symm, hsize.symm, fun j t u ht hu => ?_⟩
  obtain ⟨a, b, ha, hb, hab⟩ := hf j u t hu ht
  exact ⟨b, a, hb, ha, hab.symm⟩

theorem Same.trans (h : Same A B a b) (h' : Same B C b c) : Same A C a c := by
  obtain ⟨R, hr, h⟩ := h
  obtain ⟨S, hs, h'⟩ := h'
  refine ⟨fun r t => ∃ s, R r s ∧ S s t, fun r t ⟨s, h1, h2⟩ => ?_, h.trans h'⟩
  obtain ⟨x, y, hx, hy, hn, hsize, hf⟩ := hr r s h1
  obtain ⟨y', z, hy', hz, hn', hsize', hf'⟩ := hs s t h2
  rw [hy] at hy'; cases hy'
  refine ⟨x, z, hx, hz, hn.trans hn', hsize.trans hsize', fun j t u ht hu => ?_⟩
  have hlt : j < y.fields.size := hsize ▸ (Array.getElem?_eq_some_iff.mp ht).1
  obtain ⟨a, b, ha, hb, hab⟩ := hf j t _ ht (Array.getElem?_eq_getElem hlt)
  obtain ⟨b', c, hb', hc, hbc⟩ := hf' j _ u (Array.getElem?_eq_getElem hlt) hu
  rw [hb] at hb'; cases hb'
  exact ⟨a, c, ha, hc, hab.trans hbc⟩

/-- State `j` of version A is state `k` of version B: the same kind of scope, name, meaning and types. -/
def SameState (A : Module) (j : Nat) (B : Module) (k : Nat) : Prop :=
  ∃ x xs y ys p, A.stateAt j = some (x, xs) ∧ B.stateAt k = some (y, ys) ∧ x.name = y.name ∧ x.means = y.means ∧
    A.path x.scope.toNat = some p ∧ B.path y.scope.toNat = some p ∧ xs.size = ys.size ∧
    ∀ (n : Nat) t u, xs[n]? = some t → ys[n]? = some u → ∃ a b, A.ty t = some a ∧ B.ty u = some b ∧ Same A B a b

/-! ## Working it out -/

/-- Which records of A are the same as which of B -/
abbrev Pairs := Array (Array Bool)

def Pairs.has (pairs : Pairs) (r s : UInt16) : Bool := (pairs.getD r.toNat #[]).getD s.toNat false

/-- `fuel` is how deep types can be inside each other. -/
def alike (A B : Module) (pairs : Pairs) : Nat → Ty → Ty → Bool
  | 0, _, _ => false
  | fuel + 1, a, b =>
    let both (t u : UInt16) : Bool := match A.ty t, B.ty u with
      | some x, some y => alike A B pairs fuel x y
      | _, _ => false
    match a, b with
    | .int, .int | .num, .num | .bool, .bool | .text, .text => true
    | .list t, .list u | .opt t, .opt u => both t u
    | .map k t, .map l u => both k l && both t u
    | .record r, .record s => pairs.has r s
    | .scope k, .scope l => (A.path k.toNat).isSome && A.path k.toNat == B.path l.toNat
    | _, _ => false

/-- Types by their numbers, one by one -/
def alikeAll (A B : Module) (pairs : Pairs) (ts us : Array UInt16) : Bool :=
  ts.size = us.size && Nat.all ts.size fun j _ => match A.ty ts[j], us[j]?.bind B.ty with
    | some x, some y => alike A B pairs (A.types.size + 1) x y
    | _, _ => false

def alikeRecords (A B : Module) (pairs : Pairs) (r s : Nat) : Bool :=
  match A.records[r]?, B.records[s]? with
  | some x, some y => x.name = y.name && alikeAll A B pairs x.fields y.fields
  | _, _ => false

/-- Leaves out records whose fields differ, until nothing changes. -/
def shrink (A B : Module) : Nat → Pairs → Pairs
  | 0, pairs => pairs
  | rounds + 1, pairs =>
    let new := pairs.mapIdx fun r row => row.mapIdx fun s same => same && alikeRecords A B pairs r s
    if new == pairs then pairs else shrink A B rounds new

/-- All in it have fields that are the same by it. The proof only uses this. -/
def Pairs.closed (A B : Module) (pairs : Pairs) : Bool :=
  Nat.all pairs.size fun r _ => Nat.all pairs[r].size fun s _ => !pairs[r][s] || alikeRecords A B pairs r s

def samePairs (A B : Module) : Pairs :=
  let pairs := shrink A B (A.records.size * B.records.size + 1) (A.records.map fun _ => B.records.map fun _ => true)
  if pairs.closed A B then pairs else #[]

def sameState (A : Module) (pairs : Pairs) (j : Nat) (B : Module) (k : Nat) : Bool :=
  match A.stateAt j, B.stateAt k with
  | some (x, xs), some (y, ys) => x.name = y.name && x.means = y.means && (A.path x.scope.toNat).isSome &&
    A.path x.scope.toNat == B.path y.scope.toNat && alikeAll A B pairs xs ys
  | _, _ => false

/-! ## It's right when it says yes -/

theorem all_true : ∀ {n : Nat} {p : (i : Nat) → i < n → Bool}, Nat.all n p = true → ∀ i h, p i h = true
  | 0, _, _, _, h => absurd h (Nat.not_lt_zero _)
  | n + 1, p, hp, i, h => by
    rw [Nat.all, Bool.and_eq_true] at hp
    rcases Nat.lt_succ_iff_lt_or_eq.mp h with h' | h'
    · exact all_true hp.1 i h'
    · subst h'; exact hp.2

theorem alike_right : ∀ {fuel a b}, alike A B pairs fuel a b = true → Alike A B (fun r s => pairs.has r s = true) a b
  | 0, _, _, h => by simp [alike] at h
  | fuel + 1, a, b, h => by
    have both : ∀ {t u : UInt16}, (match A.ty t, B.ty u with
        | some x, some y => alike A B pairs fuel x y
        | _, _ => false) = true →
        ∃ x y, A.ty t = some x ∧ B.ty u = some y ∧ Alike A B (fun r s => pairs.has r s = true) x y := by
      intro t u h
      split at h
      · next x y hx hy => exact ⟨x, y, hx, hy, alike_right h⟩
      · cases h
    unfold alike at h
    dsimp only at h
    split at h
    · exact .int
    · exact .num
    · exact .bool
    · exact .text
    · obtain ⟨_, _, h1, h2, h3⟩ := both h; exact .list h1 h2 h3
    · obtain ⟨_, _, h1, h2, h3⟩ := both h; exact .opt h1 h2 h3
    · rw [Bool.and_eq_true] at h
      obtain ⟨_, _, h1, h2, h3⟩ := both h.1
      obtain ⟨_, _, h4, h5, h6⟩ := both h.2
      exact .map h1 h2 h3 h4 h5 h6
    · exact .record h
    · simp only [Bool.and_eq_true, beq_iff_eq] at h
      obtain ⟨p, hp⟩ := Option.isSome_iff_exists.mp h.1
      exact .scope hp (h.2 ▸ hp)
    · cases h

theorem alikeAll_right (h : alikeAll A B pairs ts us = true) : ts.size = us.size ∧
    ∀ (j : Nat) t u, ts[j]? = some t → us[j]? = some u →
      ∃ a b, A.ty t = some a ∧ B.ty u = some b ∧ Alike A B (fun r s => pairs.has r s = true) a b := by
  simp only [alikeAll, Bool.and_eq_true, decide_eq_true_eq] at h
  refine ⟨h.1, fun j t u ht hu => ?_⟩
  obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp ht
  have := all_true h.2 j hlt
  simp only [e, hu, Option.bind_some] at this
  split at this
  · next x y hx hy => exact ⟨x, y, hx, hy, alike_right this⟩
  · cases this

theorem closed_right (h : Pairs.closed A B pairs = true) (r s : UInt16) (hs : pairs.has r s = true) :
    AlikeRecords A B (fun r s => pairs.has r s = true) r s := by
  have : alikeRecords A B pairs r.toNat s.toNat = true := by
    simp only [Pairs.has, Array.getD_eq_getD_getElem?] at hs
    by_cases h1 : r.toNat < pairs.size
    · by_cases h2 : s.toNat < pairs[r.toNat].size
      · have := all_true (all_true h _ h1) _ h2
        simp_all
      · simp_all
    · simp_all
  unfold alikeRecords at this
  split at this
  · next x y hx hy =>
    simp only [Bool.and_eq_true, decide_eq_true_eq] at this
    exact ⟨x, y, hx, hy, this.1, alikeAll_right this.2⟩
  · cases this

theorem samePairs_right (r s : UInt16) (h : (samePairs A B).has r s = true) :
    AlikeRecords A B (fun r s => (samePairs A B).has r s = true) r s := by
  refine closed_right ?_ r s h
  unfold samePairs
  dsimp only
  split
  · assumption
  · rfl

theorem sameState_right (h : sameState A (samePairs A B) j B k = true) : SameState A j B k := by
  unfold sameState at h
  split at h
  · next x xs y ys hx hy =>
    simp only [Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at h
    obtain ⟨⟨⟨⟨h1, h2⟩, h3⟩, h4⟩, h5⟩ := h
    obtain ⟨p, hp⟩ := Option.isSome_iff_exists.mp h3
    obtain ⟨h6, h7⟩ := alikeAll_right h5
    refine ⟨x, xs, y, ys, p, hx, hy, h1, h2, hp, h4 ▸ hp, h6, fun n t u ht hu => ?_⟩
    obtain ⟨a, b, ha, hb, hab⟩ := h7 n t u ht hu
    exact ⟨a, b, ha, hb, _, samePairs_right, hab⟩
  · cases h

/-! ## A version is the same as itself -/

/-- What the check says about the tables, as far as `Same` needs it -/
structure Tables (m : Module) : Prop where
  types : ∀ {t : UInt16} {type}, m.ty t = some type → m.checkType t.toNat type = true
  fields : ∀ {r : Nat} {x}, m.records[r]? = some x → ∀ t ∈ x.fields, (m.ty t).isSome = true
  scopes : ∀ {k : Nat} {x}, m.scopes[k]? = some x → x.parent.toNat ≤ k

theorem path_some (hm : Tables m) : ∀ (kind : Nat), kind = 0 ∨ (m.kind? kind).isSome = true → ∃ p, m.path kind = some p := by
  intro kind
  induction kind using Nat.strongRecOn with
  | ind kind ih =>
    intro h
    rw [Module.path]
    split
    · exact ⟨_, rfl⟩
    · next hk =>
      have h := h.resolve_left hk
      simp only [Module.kind?, hk, ite_false] at h
      obtain ⟨x, hx⟩ := Option.isSome_iff_exists.mp h
      have hp := hm.scopes hx
      have hlt := (Array.getElem?_eq_some_iff.mp hx).1
      have hlt' : x.parent.toNat < kind := by omega
      simp only [hx, hlt', ite_true]
      obtain ⟨p, hp⟩ := ih _ hlt' (by
        by_cases e : x.parent.toNat = 0
        · exact .inl e
        · refine .inr ?_
          simp only [Module.kind?, e, ite_false]
          rw [Array.getElem?_eq_getElem (by omega)]; rfl)
      exact ⟨_, by rw [hp]; rfl⟩

theorem Alike.rfl (hm : Tables m) (hr : ∀ r : UInt16, r.toNat < m.records.size → R r r) :
    ∀ (n : Nat) (type : Ty), n ≤ m.types.size → m.checkType n type = true → Alike m m R type type := by
  intro n
  induction n using Nat.strongRecOn with
  | ind n ih =>
    intro type hn h
    have inner : ∀ {t : UInt16}, t.toNat < n → ∃ x, m.ty t = some x ∧ Alike m m R x x := fun {t} hlt => by
      have hx : m.ty t = some m.types[t.toNat] := Array.getElem?_eq_getElem (by omega)
      exact ⟨_, hx, ih _ hlt _ (by omega) (hm.types hx)⟩
    cases type with
    | int => exact .int
    | num => exact .num
    | bool => exact .bool
    | text => exact .text
    | list t =>
      obtain ⟨x, hx, h'⟩ := inner (t := t) (by simpa [Module.checkType] using h)
      exact .list hx hx h'
    | map k t =>
      simp only [Module.checkType, Bool.and_eq_true, decide_eq_true_eq] at h
      obtain ⟨x, hx, h'⟩ := inner h.1.1
      obtain ⟨y, hy, h''⟩ := inner h.1.2
      exact .map hx hx h' hy hy h''
    | record r => exact .record (hr r (by simpa [Module.checkType] using h))
    | opt t =>
      simp only [Module.checkType, Bool.and_eq_true, decide_eq_true_eq] at h
      obtain ⟨x, hx, h'⟩ := inner h.1
      exact .opt hx hx h'
    | scope k =>
      obtain ⟨p, hp⟩ := path_some hm k.toNat (.inr (by simpa [Module.checkType] using h))
      exact .scope hp hp

theorem Same.rfl (hm : Tables m) (h : m.ty t = some type) : Same m m type type := by
  have each : ∀ {t : UInt16} {type}, m.ty t = some type →
      Alike m m (fun r s => r = s ∧ r.toNat < m.records.size) type type := fun {t type} h =>
    Alike.rfl hm (fun _ hr => ⟨Eq.refl _, hr⟩) t.toNat type
      (Nat.le_of_lt (Array.getElem?_eq_some_iff.mp h).1) (hm.types h)
  refine ⟨_, fun r s ⟨e, hr⟩ => ?_, each h⟩
  subst e
  have hx := Array.getElem?_eq_getElem hr
  refine ⟨_, _, hx, hx, Eq.refl _, Eq.refl _, fun j t u ht hu => ?_⟩
  rw [ht] at hu; cases hu
  obtain ⟨type, hty⟩ := Option.isSome_iff_exists.mp (hm.fields hx t (Array.mem_of_getElem? ht))
  exact ⟨type, type, hty, hty, each hty⟩

theorem tables_good (hm : m.check = true) : Tables m := by
  simp only [Module.check, Module.checkTables, Bool.and_eq_true] at hm
  obtain ⟨⟨⟨h1, h2⟩, h3⟩, _⟩ := hm
  refine ⟨fun {t type} h => ?_, fun {r x} h t ht => ?_, fun {k x} h => ?_⟩
  · obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
    exact e ▸ all_true h1 _ hlt
  · have := Array.all_eq_true_iff_forall_mem.mp h2 x (Array.mem_of_getElem? h)
    simp only [Bool.and_eq_true] at this
    exact Array.all_eq_true_iff_forall_mem.mp this.2 t ht
  · obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
    have := all_true h3.1.1.1.1.1.1.1 _ hlt
    simp only [Bool.and_eq_true, decide_eq_true_eq] at this
    exact e ▸ this.1

end Drip
