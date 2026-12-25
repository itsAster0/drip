import Drip.Check

/-! When types, states and kinds of scopes of two versions are the same: they look the same all the way down. A record can lead
back to itself, also through a function, so this goes by a relation between the records and types of functions of both that holds for
their parts again. -/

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

/-- Two types look the same, when those records and types of functions are the same that `R` says are. -/
inductive Alike (A B : Module) (R : Ty → Ty → Prop) : Ty → Ty → Prop where
  | int : Alike A B R .int .int
  | num : Alike A B R .num .num
  | bool : Alike A B R .bool .bool
  | text : Alike A B R .text .text
  | list : A.ty t = some x → B.ty u = some y → Alike A B R x y → Alike A B R (.list t) (.list u)
  | map : A.ty k = some a → B.ty l = some b → Alike A B R a b → A.ty t = some x → B.ty u = some y → Alike A B R x y →
      Alike A B R (.map k t) (.map l u)
  | record : R (.record r) (.record s) → Alike A B R (.record r) (.record s)
  | opt : A.ty t = some x → B.ty u = some y → Alike A B R x y → Alike A B R (.opt t) (.opt u)
  | scope : A.path k.toNat = some p → B.path l.toNat = some p → Alike A B R (.scope k) (.scope l)
  | func : R (.func f) (.func g) → Alike A B R (.func f) (.func g)

/-- As many types, and each looks the same. -/
def AlikeRow (A B : Module) (R : Ty → Ty → Prop) (ts us : Array UInt16) : Prop :=
  ts.size = us.size ∧ ∀ (j : Nat) t u, ts[j]? = some t → us[j]? = some u →
    ∃ a b, A.ty t = some a ∧ B.ty u = some b ∧ Alike A B R a b

/-- Both take nothing along, or the same. -/
def AlikeAlong (R : Ty → Ty → Prop) : Option UInt16 → Option UInt16 → Prop
  | none, none => True
  | some r, some s => R (.record r) (.record s)
  | _, _ => False

/-- Records with the same name, and fields that look the same. Or types of functions with the same name, inputs and results, and as
many functions that take the same along. -/
def AlikeParts (A B : Module) (R : Ty → Ty → Prop) : Ty → Ty → Prop
  | .record r, .record s => ∃ x y, A.records[r.toNat]? = some x ∧ B.records[s.toNat]? = some y ∧ x.name = y.name ∧
      AlikeRow A B R x.fields y.fields
  | .func f, .func g => ∃ x y, A.values[f.toNat]? = some x ∧ B.values[g.toNat]? = some y ∧ x.name = y.name ∧
      AlikeRow A B R x.inputs y.inputs ∧ AlikeRow A B R x.results y.results ∧ x.cases.size = y.cases.size ∧
      ∀ (j : Nat) c d, x.cases[j]? = some c → y.cases[j]? = some d → AlikeAlong R c.takes d.takes
  | _, _ => False

/-- Type `a` of version A is type `b` of version B. -/
def Same (A B : Module) (a b : Ty) : Prop :=
  ∃ R : Ty → Ty → Prop, (∀ a b, R a b → AlikeParts A B R a b) ∧ Alike A B R a b

theorem Alike.symm (h : Alike A B R a b) : Alike B A (fun a b => R b a) b a := by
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
  | func h => exact .func h

theorem Alike.trans (h : Alike A B R a b) (h' : Alike B C S b c) : Alike A C (fun a c => ∃ b, R a b ∧ S b c) a c := by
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
  | func h => cases h' with | func h' => exact .func ⟨_, h, h'⟩

theorem AlikeRow.symm (h : AlikeRow A B R ts us) : AlikeRow B A (fun a b => R b a) us ts :=
  ⟨h.1.symm, fun j t u ht hu => have ⟨a, b, ha, hb, hab⟩ := h.2 j u t hu ht; ⟨b, a, hb, ha, hab.symm⟩⟩

theorem AlikeRow.trans (h : AlikeRow A B R ts us) (h' : AlikeRow B C S us vs) :
    AlikeRow A C (fun a c => ∃ b, R a b ∧ S b c) ts vs := by
  refine ⟨h.1.trans h'.1, fun j t v ht hv => ?_⟩
  have hu := Array.getElem?_eq_getElem (h.1 ▸ (Array.getElem?_eq_some_iff.mp ht).1)
  obtain ⟨a, b, ha, hb, hab⟩ := h.2 j t _ ht hu
  obtain ⟨b', c, hb', hc, hbc⟩ := h'.2 j _ v hu hv
  rw [hb] at hb'; cases hb'
  exact ⟨a, c, ha, hc, hab.trans hbc⟩

theorem AlikeAlong.symm (h : AlikeAlong R r s) : AlikeAlong (fun a b => R b a) s r := by
  cases r <;> cases s <;> exact h

theorem AlikeAlong.trans (h : AlikeAlong R r s) (h' : AlikeAlong S s t) : AlikeAlong (fun a c => ∃ b, R a b ∧ S b c) r t := by
  cases r <;> cases s <;> cases t <;> first | exact h.elim | exact h'.elim | trivial | exact ⟨_, h, h'⟩

theorem AlikeParts.symm (h : AlikeParts A B R a b) : AlikeParts B A (fun a b => R b a) b a := by
  cases a <;> cases b <;> try exact h.elim
  · obtain ⟨x, y, hx, hy, hn, hf⟩ := h
    exact ⟨y, x, hy, hx, hn.symm, hf.symm⟩
  · obtain ⟨x, y, hx, hy, hn, h1, h2, h3, h4⟩ := h
    exact ⟨y, x, hy, hx, hn.symm, h1.symm, h2.symm, h3.symm, fun j c d hc hd => (h4 j d c hd hc).symm⟩

theorem AlikeParts.trans (h : AlikeParts A B R a b) (h' : AlikeParts B C S b c) :
    AlikeParts A C (fun a c => ∃ b, R a b ∧ S b c) a c := by
  cases a <;> cases b <;> (try exact h.elim) <;> cases c <;> try exact h'.elim
  · obtain ⟨x, y, hx, hy, hn, hf⟩ := h
    obtain ⟨y', z, hy', hz, hn', hf'⟩ := h'
    rw [hy] at hy'; cases hy'
    exact ⟨x, z, hx, hz, hn.trans hn', hf.trans hf'⟩
  · obtain ⟨x, y, hx, hy, hn, h1, h2, h3, h4⟩ := h
    obtain ⟨y', z, hy', hz, hn', h1', h2', h3', h4'⟩ := h'
    rw [hy] at hy'; cases hy'
    refine ⟨x, z, hx, hz, hn.trans hn', h1.trans h1', h2.trans h2', h3.trans h3', fun j c e hc he => ?_⟩
    have hd := Array.getElem?_eq_getElem (h3 ▸ (Array.getElem?_eq_some_iff.mp hc).1)
    exact (h4 j c _ hc hd).trans (h4' j _ e hd he)

theorem Same.symm (h : Same A B a b) : Same B A b a :=
  have ⟨R, hr, h⟩ := h
  ⟨fun a b => R b a, fun a b hs => (hr b a hs).symm, h.symm⟩

theorem Same.trans (h : Same A B a b) (h' : Same B C b c) : Same A C a c :=
  have ⟨R, hr, h⟩ := h
  have ⟨S, hs, h'⟩ := h'
  ⟨fun a c => ∃ b, R a b ∧ S b c, fun a c ⟨b, h1, h2⟩ => (hr a b h1).trans (hs b c h2), h.trans h'⟩

/-- State `j` of version A is state `k` of version B: the same kind of scope, name, meaning and types. -/
def SameState (A : Module) (j : Nat) (B : Module) (k : Nat) : Prop :=
  ∃ x xs y ys p, A.stateAt j = some (x, xs) ∧ B.stateAt k = some (y, ys) ∧ x.name = y.name ∧ x.means = y.means ∧
    A.path x.scope.toNat = some p ∧ B.path y.scope.toNat = some p ∧ xs.size = ys.size ∧
    ∀ (n : Nat) t u, xs[n]? = some t → ys[n]? = some u → ∃ a b, A.ty t = some a ∧ B.ty u = some b ∧ Same A B a b

/-! ## Working it out -/

/-- Which things of A are the same as which of B, by their places -/
abbrev Pairs := Array (Array Bool)

def Pairs.at (pairs : Pairs) (r s : UInt16) : Bool := (pairs.getD r.toNat #[]).getD s.toNat false

/-- Which records, and which types of functions -/
structure Pairing where
  records : Pairs := #[]
  values : Pairs := #[]
  deriving BEq

def Pairing.has (pairs : Pairing) : Ty → Ty → Bool
  | .record r, .record s => pairs.records.at r s
  | .func f, .func g => pairs.values.at f g
  | _, _ => false

/-- `fuel` is how deep types can be inside each other. -/
def alike (A B : Module) (pairs : Pairing) : Nat → Ty → Ty → Bool
  | 0, _, _ => false
  | fuel + 1, a, b =>
    let both (t u : UInt16) : Bool := match A.ty t, B.ty u with
      | some x, some y => alike A B pairs fuel x y
      | _, _ => false
    match a, b with
    | .int, .int | .num, .num | .bool, .bool | .text, .text => true
    | .list t, .list u | .opt t, .opt u => both t u
    | .map k t, .map l u => both k l && both t u
    | .record _, .record _ | .func _, .func _ => pairs.has a b
    | .scope k, .scope l => (A.path k.toNat).isSome && A.path k.toNat == B.path l.toNat
    | _, _ => false

/-- Types by their numbers, one by one -/
def alikeAll (A B : Module) (pairs : Pairing) (ts us : Array UInt16) : Bool :=
  ts.size = us.size && Nat.all ts.size fun j _ => match A.ty ts[j], us[j]?.bind B.ty with
    | some x, some y => alike A B pairs (A.types.size + 1) x y
    | _, _ => false

def alikeRecords (A B : Module) (pairs : Pairing) (r s : Nat) : Bool :=
  match A.records[r]?, B.records[s]? with
  | some x, some y => x.name = y.name && alikeAll A B pairs x.fields y.fields
  | _, _ => false

def alikeAlong (pairs : Pairing) : Option UInt16 → Option UInt16 → Bool
  | none, none => true
  | some r, some s => pairs.has (.record r) (.record s)
  | _, _ => false

def alikeValues (A B : Module) (pairs : Pairing) (f g : Nat) : Bool :=
  match A.values[f]?, B.values[g]? with
  | some x, some y => x.name = y.name && alikeAll A B pairs x.inputs y.inputs && alikeAll A B pairs x.results y.results &&
    x.cases.size = y.cases.size && Nat.all x.cases.size fun j _ => match y.cases[j]? with
      | some d => alikeAlong pairs x.cases[j].takes d.takes
      | none => false
  | _, _ => false

def Pairs.keep (pairs : Pairs) (p : Nat → Nat → Bool) : Pairs :=
  pairs.mapIdx fun r row => row.mapIdx fun s same => same && p r s

/-- Leaves out those that differ, until nothing changes. -/
def shrink (A B : Module) : Nat → Pairing → Pairing
  | 0, pairs => pairs
  | rounds + 1, pairs =>
    let new := { records := pairs.records.keep (alikeRecords A B pairs), values := pairs.values.keep (alikeValues A B pairs) }
    if new == pairs then pairs else shrink A B rounds new

/-- `p` holds for all that are in it. -/
def Pairs.all (pairs : Pairs) (p : Nat → Nat → Bool) : Bool :=
  Nat.all pairs.size fun r _ => Nat.all pairs[r].size fun s _ => !pairs[r][s] || p r s

/-- All in it have parts that are the same by it. The proof only uses this. -/
def Pairing.closed (A B : Module) (pairs : Pairing) : Bool :=
  pairs.records.all (alikeRecords A B pairs) && pairs.values.all (alikeValues A B pairs)

def samePairs (A B : Module) : Pairing :=
  let first := { records := A.records.map fun _ => B.records.map fun _ => true, values := A.values.map fun _ => B.values.map fun _ => true }
  let pairs := shrink A B (A.records.size * B.records.size + A.values.size * B.values.size + 1) first
  if pairs.closed A B then pairs else {}

def sameState (A : Module) (pairs : Pairing) (j : Nat) (B : Module) (k : Nat) : Bool :=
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

theorem alike_right : ∀ {fuel a b}, alike A B pairs fuel a b = true → Alike A B (pairs.has · ·) a b
  | 0, _, _, h => by simp [alike] at h
  | fuel + 1, a, b, h => by
    have both : ∀ {t u : UInt16}, (match A.ty t, B.ty u with
        | some x, some y => alike A B pairs fuel x y
        | _, _ => false) = true →
        ∃ x y, A.ty t = some x ∧ B.ty u = some y ∧ Alike A B (pairs.has · ·) x y := by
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
    · exact .func h
    · simp only [Bool.and_eq_true, beq_iff_eq] at h
      obtain ⟨p, hp⟩ := Option.isSome_iff_exists.mp h.1
      exact .scope hp (h.2 ▸ hp)
    · cases h

theorem alikeAll_right (h : alikeAll A B pairs ts us = true) : AlikeRow A B (pairs.has · ·) ts us := by
  simp only [alikeAll, Bool.and_eq_true, decide_eq_true_eq] at h
  refine ⟨h.1, fun j t u ht hu => ?_⟩
  obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp ht
  have := all_true h.2 j hlt
  simp only [e, hu, Option.bind_some] at this
  split at this
  · next x y hx hy => exact ⟨x, y, hx, hy, alike_right this⟩
  · cases this

theorem pairs_all {pairs : Pairs} (h : pairs.all p = true) {r s : UInt16} (hs : pairs.at r s = true) : p r.toNat s.toNat = true := by
  simp only [Pairs.at, Array.getD_eq_getD_getElem?] at hs
  by_cases h1 : r.toNat < pairs.size
  · by_cases h2 : s.toNat < pairs[r.toNat].size
    · have := all_true (all_true h _ h1) _ h2
      simp_all
    · simp_all
  · simp_all

theorem closed_right {pairs : Pairing} (h : pairs.closed A B = true) (a b : Ty) (hs : pairs.has a b = true) :
    AlikeParts A B (pairs.has · ·) a b := by
  rw [Pairing.closed, Bool.and_eq_true] at h
  unfold Pairing.has at hs
  split at hs
  · have := pairs_all h.1 hs
    unfold alikeRecords at this
    split at this
    · next x y hx hy =>
      simp only [Bool.and_eq_true, decide_eq_true_eq] at this
      exact ⟨x, y, hx, hy, this.1, alikeAll_right this.2⟩
    · cases this
  · have := pairs_all h.2 hs
    unfold alikeValues at this
    split at this
    · next x y hx hy =>
      simp only [Bool.and_eq_true, decide_eq_true_eq] at this
      refine ⟨x, y, hx, hy, this.1.1.1.1, alikeAll_right this.1.1.1.2, alikeAll_right this.1.1.2, this.1.2, fun j c d hc hd => ?_⟩
      obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp hc
      have := all_true this.2 j hlt
      simp only [hd, e] at this
      unfold alikeAlong at this
      split at this
      · next e1 e2 => rw [e1, e2]; trivial
      · next e1 e2 => rw [e1, e2]; exact this
      · cases this
    · cases this
  · cases hs

theorem samePairs_right (a b : Ty) (h : (samePairs A B).has a b = true) :
    AlikeParts A B ((samePairs A B).has · ·) a b := by
  refine closed_right ?_ a b h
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
  values : ∀ {k : Nat} {x}, m.values[k]? = some x → (∀ t ∈ x.inputs, (m.ty t).isSome = true) ∧
    (∀ t ∈ x.results, (m.ty t).isSome = true) ∧ ∀ c ∈ x.cases, ∀ r, c.takes = some r → r.toNat < m.records.size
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

/-- It's a record or a type of functions, and it's there. -/
def Module.hasParts (m : Module) : Ty → Prop
  | .record r => r.toNat < m.records.size
  | .func f => f.toNat < m.values.size
  | _ => False

theorem Alike.rfl (hm : Tables m) (hr : ∀ a, m.hasParts a → R a a) :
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
    | record r => exact .record (hr _ (by simpa [Module.checkType, Module.hasParts] using h))
    | func f => exact .func (hr _ (by simpa [Module.checkType, Module.hasParts] using h))
    | opt t =>
      simp only [Module.checkType, Bool.and_eq_true, decide_eq_true_eq] at h
      obtain ⟨x, hx, h'⟩ := inner h.1
      exact .opt hx hx h'
    | scope k =>
      obtain ⟨p, hp⟩ := path_some hm k.toNat (.inr (by simpa [Module.checkType] using h))
      exact .scope hp hp

theorem Same.rfl (hm : Tables m) (h : m.ty t = some type) : Same m m type type := by
  have each : ∀ {t : UInt16} {type}, m.ty t = some type →
      Alike m m (fun a b => a = b ∧ m.hasParts a) type type := fun {t type} h =>
    Alike.rfl hm (fun _ hr => ⟨Eq.refl _, hr⟩) t.toNat type
      (Nat.le_of_lt (Array.getElem?_eq_some_iff.mp h).1) (hm.types h)
  have row : ∀ {ts : Array UInt16}, (∀ t ∈ ts, (m.ty t).isSome = true) → AlikeRow m m (fun a b => a = b ∧ m.hasParts a) ts ts :=
    fun {ts} h => ⟨Eq.refl _, fun j t u ht hu => by
      rw [ht] at hu; cases hu
      obtain ⟨type, hty⟩ := Option.isSome_iff_exists.mp (h t (Array.mem_of_getElem? ht))
      exact ⟨type, type, hty, hty, each hty⟩⟩
  refine ⟨_, fun a b ⟨e, hr⟩ => ?_, each h⟩
  subst e
  cases a <;> try exact hr.elim
  · have hx := Array.getElem?_eq_getElem hr
    exact ⟨_, _, hx, hx, Eq.refl _, row (hm.fields hx)⟩
  · have hx := Array.getElem?_eq_getElem hr
    obtain ⟨h1, h2, h3⟩ := hm.values hx
    refine ⟨_, _, hx, hx, Eq.refl _, row h1, row h2, Eq.refl _, fun j c d hc hd => ?_⟩
    rw [hc] at hd; cases hd
    have h3 := h3 c (Array.mem_of_getElem? hc)
    cases e : c.takes with
    | none => trivial
    | some r => exact ⟨Eq.refl _, h3 r e⟩

theorem tables_good (hm : m.check = true) : Tables m := by
  simp only [Module.check, Module.checkTables, Module.checkFunctions, Bool.and_eq_true] at hm
  obtain ⟨⟨⟨⟨h1, h2⟩, h3⟩, h4⟩, _⟩ := hm
  refine ⟨fun {t type} h => ?_, fun {r x} h t ht => ?_, fun {k x} h => ?_, fun {k x} h => ?_⟩
  · obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
    exact e ▸ all_true h1 _ hlt
  · have := Array.all_eq_true_iff_forall_mem.mp h2 x (Array.mem_of_getElem? h)
    simp only [Bool.and_eq_true] at this
    exact Array.all_eq_true_iff_forall_mem.mp this.2 t ht
  · have := Array.all_eq_true_iff_forall_mem.mp h4.1 x (Array.mem_of_getElem? h)
    simp only [Module.checkValues, Bool.and_eq_true] at this
    refine ⟨Array.all_eq_true_iff_forall_mem.mp this.1.1.1.1.1, Array.all_eq_true_iff_forall_mem.mp this.1.1.1.1.2,
      fun c hc r hr => ?_⟩
    have := Array.all_eq_true_iff_forall_mem.mp this.2 c hc
    obtain ⟨_, _, h⟩ := Option.any_eq_true _ _ |>.mp this
    obtain ⟨types, h, _⟩ := Option.any_eq_true _ _ |>.mp h
    simp only [Module.along, hr, Module.fieldsOf, Option.map_eq_some_iff] at h
    obtain ⟨_, h, _⟩ := h
    exact (Array.getElem?_eq_some_iff.mp h).1
  · obtain ⟨hlt, e⟩ := Array.getElem?_eq_some_iff.mp h
    have := all_true h3.1.1.1.1.1.1 _ hlt
    simp only [Bool.and_eq_true, decide_eq_true_eq] at this
    exact e ▸ this.1

end Drip
