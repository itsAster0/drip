import Drip.Share

/-! Lists that states, notes and other tasks hold, in the memory of [Share](Share.lean).

One rule: **what goes from a task to a state, a note or another task gets the mark first.** Then a list without the mark belongs to
one task. `others_same` says that nothing a task does changes what the others hold, and `turn` that this is still so when another
task goes on. All of it holds for every module, also one that the check refuses. -/

namespace Drip.Share

deriving instance DecidableEq for Val

/-- `P` holds for all values that this task can come to: its registers, those of the functions that wait, and what is in lists. -/
def All (o : State) (P : Val → Prop) : Prop :=
  (∀ v ∈ o.regs, P v) ∧ (∀ w ∈ o.stack, ∀ v ∈ w.regs, P v) ∧ ∀ (q : Nat) c, o.cells[q]? = some c → ∀ v ∈ c.items, P v

/-- It says nothing about what isn't a list. -/
def Basic (P : Val → Prop) : Prop := (∀ n, P (.int n)) ∧ P .junk

def Known (o : State) (v : Val) : Prop := ∀ P, Basic P → All o P → P v

/-- What some steps from `o` to `o'` leave alone. -/
structure Rel (o o' : State) : Prop where
  grows : o.cells.size ≤ o'.cells.size
  /-- It only holds what it held or what is new. -/
  all : ∀ P, Basic P → All o P → (∀ p, o.cells.size ≤ p → p < o'.cells.size → P (.ref p)) → All o' P
  /-- A list with the mark stays as it is, and so does one that the task doesn't hold. -/
  cell : ∀ (p : Nat) c, o.cells[p]? = some c → (c.marked = true ∨ All o (· ≠ .ref p)) → o'.cells[p]? = some c

theorem lt_of_some {cells : Cells} (h : cells[p]? = some c) : p < cells.size := (Array.getElem?_eq_some_iff.mp h).1

theorem basic_ne (p : Nat) : Basic (· ≠ .ref p) := ⟨nofun, nofun⟩

theorem Rel.trans (h : Rel a b) (h' : Rel b c) : Rel a c where
  grows := Nat.le_trans h.grows h'.grows
  all P hb ha hn := h'.all P hb (h.all P hb ha fun p h1 h2 => hn p h1 (Nat.lt_of_lt_of_le h2 h'.grows)) fun p h1 h2 =>
    hn p (Nat.le_trans h.grows h1) h2
  cell p x hx ho := h'.cell p x (h.cell p x hx ho) (ho.imp id fun ho => h.all _ (basic_ne p) ho fun q hq _ e => by
    cases e; exact absurd (lt_of_some hx) (Nat.not_lt.mpr hq))

/-- Only registers and places in the code change. -/
theorem Rel.regs (hc : o'.cells = o.cells) (hr : ∀ v ∈ o'.regs, Known o v) (hs : ∀ w ∈ o'.stack, ∀ v ∈ w.regs, Known o v) : Rel o o' where
  grows := by rw [hc]; exact Nat.le_refl _
  all P hb ha _ := ⟨fun v hv => hr v hv P hb ha, fun w hw v hv => hs w hw v hv P hb ha, by rw [hc]; exact ha.2.2⟩
  cell p c h _ := by rw [hc]; exact h

theorem known_reg (h : v ∈ o.regs) : Known o v := fun _ _ ha => ha.1 v h
theorem known_stack (h : w ∈ o.stack) (hv : v ∈ w.regs) : Known o v := fun _ _ ha => ha.2.1 w h v hv
theorem known_item {q : Nat} {c : Cell} (h : o.cells[q]? = some c) (hv : v ∈ c.items) : Known o v := fun _ _ ha => ha.2.2 q c h v hv

theorem Rel.move (hc : o'.cells = o.cells) (hr : o'.regs = o.regs) (hs : o'.stack = o.stack) : Rel o o' :=
  .regs hc (fun _ hv => known_reg (hr ▸ hv)) (fun _ hw _ hv => known_stack (hs ▸ hw) hv)

theorem mem_put {vs : Array Val} (h : w ∈ vs.setIfInBounds r v) : w ∈ vs ∨ w = v := by
  obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp h
  rw [Array.getElem?_setIfInBounds] at hj
  split at hj
  · split at hj
    · exact .inr (by cases hj; rfl)
    · cases hj
  · exact .inl (Array.mem_iff_getElem?.mpr ⟨j, hj⟩)

theorem put_ok {o : State} (h : o.put r v = .ok o') : o' = { o with regs := o.regs.setIfInBounds r.toNat v, pc := o.pc + 1 } := by
  unfold State.put at h
  split at h <;> cases h
  rfl

theorem rel_put {o : State} (hv : Known o v) (h : o.put r v = .ok o') : Rel o o' := by
  rw [put_ok h]
  refine .regs rfl (fun w hw => ?_) fun _ hw _ hv => known_stack hw hv
  rcases mem_put hw with hw | rfl
  · exact known_reg hw
  · exact hv

/-! ## Memory -/

theorem share_get (cells : Cells) (v : Val) (q : Nat) :
    (share cells v)[q]? = (cells[q]?).map fun c => if v = .ref q then { c with marked := true } else c := by
  unfold share
  split
  · next p =>
    rw [Array.getElem?_modify]
    by_cases e : p = q
    · subst e; simp
    · rw [ite_eq_right e]
      have : Val.ref p ≠ .ref q := fun h => e (by cases h; rfl)
      cases cells[q]? <;> simp [this]
  · next h =>
    have : v ≠ .ref q := h q
    cases cells[q]? <;> simp [this]

theorem all_share {o : State} : All { o with cells := share o.cells v } P ↔ All o P := by
  refine and_congr .rfl (and_congr .rfl ⟨fun h q c hc w hw => ?_, fun h q c hc w hw => ?_⟩)
  · have e := share_get o.cells v q
    rw [hc, Option.map_some] at e
    exact h q _ e w (by split <;> exact hw)
  · simp only [share_get] at hc
    obtain ⟨d, hd, rfl⟩ := Option.map_eq_some_iff.mp hc
    exact h q d hd w (by split at hw <;> exact hw)

theorem known_share {o : State} (h : Known o w) : Known { o with cells := share o.cells v } w :=
  fun P hb ha => h P hb (all_share.mp ha)

theorem size_share (cells : Cells) (v : Val) : (share cells v).size = cells.size := by unfold share; split <;> simp

theorem rel_share {o : State} (hv : Known o v) : Rel o { o with cells := share o.cells v } where
  grows := by simp only [size_share]; exact Nat.le_refl _
  all _ _ ha _ := all_share.mpr ha
  cell p c hc ho := by
    simp only [share_get, hc, Option.map_some]
    split
    · next e => rcases ho with ho | ho
                · cases c; simp_all
                · exact absurd e (hv _ (basic_ne p) ho)
    · rfl

theorem rel_shares {ws vs : List Val} : ∀ {o : State}, (∀ v ∈ vs, Known o v) → (∀ w ∈ ws, Known o w) →
    Rel o { o with cells := vs.foldl share o.cells } ∧ (vs.foldl share o.cells).size = o.cells.size ∧
    ∀ w ∈ ws, Known { o with cells := vs.foldl share o.cells } w := by
  induction vs with
  | nil => exact fun _ hw => ⟨.move rfl rfl rfl, rfl, hw⟩
  | cons v vs ih =>
    intro o hv hw
    have h := ih (o := { o with cells := share o.cells v }) (fun w hw => known_share (hv w (.tail _ hw))) (fun w h => known_share (hw w h))
    exact ⟨(rel_share (hv v (.head _))).trans h.1, h.2.1.trans (size_share _ _), h.2.2⟩

/-- A new list, which only the running function holds -/
theorem rel_new {o : State} {items : Array Val} (hi : ∀ v ∈ items, Known o v)
    (h : ({ o with cells := o.cells.push { marked := false, items } } : State).put r (.ref o.cells.size) = .ok o') : Rel o o' := by
  rw [put_ok h]
  refine ⟨by simp, fun P hb ha hn => ⟨fun w hw => ?_, ha.2.1, fun q c hc w hw => ?_⟩, fun p c hc _ => ?_⟩
  · rcases mem_put hw with hw | rfl
    · exact ha.1 w hw
    · exact hn _ (Nat.le_refl _) (by simp)
  · simp only [Array.getElem?_push] at hc
    split at hc
    · cases hc; exact hi w hw P hb ha
    · exact ha.2.2 q c hc w hw
  · simp only [Array.getElem?_push, ite_eq_right (Nat.ne_of_lt (lt_of_some hc)), hc]

theorem rel_change {o : State} {items : Array Val} (hp : Known o (.ref p)) (hi : ∀ v ∈ items, Known o v)
    (h : o.change r p items = .ok o') : Rel o o' := by
  unfold State.change at h
  split at h
  · cases h
  · next d hd =>
    split at h
    · obtain ⟨h1, hs, h2⟩ := rel_shares (ws := items.toList) (fun v hv => known_item hd (Array.mem_toList_iff.mp hv))
        (fun v hv => hi v (Array.mem_toList_iff.mp hv))
      rw [← Array.foldl_toList] at h
      refine h1.trans (rel_new (items := items) (r := r) (fun v hv => h2 v (Array.mem_toList_iff.mpr hv)) ?_)
      simp only [hs]
      exact h
    · next hm =>
      rw [put_ok h]
      refine ⟨by simp, fun P hb ha _ => ⟨fun w hw => ?_, ha.2.1, fun q c hc w hw => ?_⟩, fun q c hc ho => ?_⟩
      · rcases mem_put hw with hw | rfl
        · exact ha.1 w hw
        · exact hp P hb ha
      · simp only [Array.getElem?_setIfInBounds] at hc
        split at hc
        · split at hc
          · cases hc; exact hi w hw P hb ha
          · cases hc
        · exact ha.2.2 q c hc w hw
      · have : p ≠ q := by
          rintro rfl
          rcases ho with ho | ho
          · cases hd.symm.trans hc; exact hm ho
          · exact hp _ (basic_ne p) ho rfl
        simp only [Array.getElem?_setIfInBounds, ite_eq_right this, hc]

/-! ## Steps -/

theorem bind_ok {x : Run α} {f : α → Run β} (h : (x >>= f) = .ok b) : ∃ a, x = .ok a ∧ f a = .ok b := by
  cases x with
  | ok a => exact ⟨a, rfl, h⟩
  | error e => cases h

theorem get_ok {o : State} (h : o.get r = .ok v) : v ∈ o.regs := by
  unfold State.get at h
  split at h <;> cases h
  exact Array.mem_iff_getElem?.mpr ⟨_, by assumption⟩

theorem list_ok {o : State} (h : o.list r = .ok (p, c)) : .ref p ∈ o.regs ∧ o.cells[p]? = some c := by
  unfold State.list at h
  split at h
  · split at h <;> cases h
    exact ⟨Array.mem_iff_getElem?.mpr ⟨_, by assumption⟩, by assumption⟩
  · cases h

theorem steps_ok {o : State} (h : o.useSteps n = .ok o') : o' = { o with steps := o.steps - n } := by
  unfold State.useSteps at h
  split at h <;> cases h
  rfl

theorem span_ok {o : State} (h : o.span b n = .ok vs) : ∀ v ∈ vs, v ∈ o.regs := by
  unfold State.span at h
  dsimp only at h
  split at h <;> cases h
  intro v hv
  obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp hv
  exact Array.mem_iff_getElem?.mpr ⟨_, get_extract hj⟩

theorem mem_fill {vs : Array Val} (h : v ∈ fill vs n) : v ∈ vs ∨ v = .junk := by
  rcases Array.mem_append.mp h with h | h
  · exact .inl h
  · exact .inr (Array.mem_replicate.mp h).2

theorem known_junk : Known o .junk := fun _ hb _ => hb.2
theorem known_int : Known o (.int n) := fun _ hb _ => hb.1 n

theorem known_fill {vs : Array Val} (h : ∀ v ∈ vs, Known o v) : ∀ v ∈ fill vs n, Known o v := fun v hv => by
  rcases mem_fill hv with hv | rfl
  · exact h v hv
  · exact known_junk

theorem step_rel (h : step m o = .ok o') : Rel o o' := by
  unfold step at h
  split at h
  · cases h
  · next i _ =>
    split at h
    · exact rel_put known_int h
    · obtain ⟨v, hv, h⟩ := bind_ok h
      have hv := known_reg (get_ok hv)
      exact (rel_share hv).trans (rel_put (known_share hv) h)
    · obtain ⟨v, hv, h⟩ := bind_ok h
      exact rel_put (known_reg (get_ok hv)) h
    · obtain ⟨v, hv, h⟩ := bind_ok h
      exact rel_put (known_reg (get_ok hv)) h
    · obtain ⟨n, _, h⟩ := bind_ok h
      dsimp only at h
      split at h
      · exact rel_put known_int h
      · cases h
    · cases h; exact .move rfl rfl rfl
    · obtain ⟨s, hs, h⟩ := bind_ok h
      cases steps_ok hs
      cases h; exact .move rfl rfl rfl
    · obtain ⟨_, _, h⟩ := bind_ok h
      obtain ⟨_, _, h⟩ := bind_ok h
      split at h <;> cases h <;> exact .move rfl rfl rfl
    · obtain ⟨s, hs, h⟩ := bind_ok h
      cases steps_ok hs
      split at h
      · cases h
      · split at h
        · cases h
        · obtain ⟨vs, hvs, h⟩ := bind_ok h
          cases h
          refine .regs rfl (known_fill fun v hv => known_reg (span_ok hvs v hv)) fun w hw v hv => ?_
          rcases List.mem_cons.mp hw with rfl | hw
          · obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp hv
            exact known_reg (Array.mem_iff_getElem?.mpr ⟨_, get_extract hj⟩)
          · exact known_stack hw hv
    · obtain ⟨vs, hvs, h⟩ := bind_ok h
      unfold State.leave at h
      split at h
      · cases h
      · next f rest hs =>
        cases h
        refine .regs rfl (known_fill fun v hv => ?_) fun w hw v hv => known_stack (hs ▸ .tail _ hw) hv
        rcases Array.mem_append.mp hv with hv | hv
        · exact known_stack (hs ▸ .head _) hv
        · exact known_reg (span_ok hvs v hv)
    · cases h
    · exact rel_new (by simp) h
    · obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
      obtain ⟨n, _, h⟩ := bind_ok h
      split at h
      · next k hk =>
        have hv : Known o (c.items.getD k .junk) := by
          rw [Array.getD_eq_getD_getElem?]
          cases e : c.items[k]? with
          | none => exact known_junk
          | some v => exact known_item (list_ok hc).2 (Array.mem_iff_getElem?.mpr ⟨k, e⟩)
        exact (rel_share hv).trans (rel_put (known_share hv) h)
      · cases h
    · obtain ⟨n, _, h⟩ := bind_ok h
      obtain ⟨v, hv, h⟩ := bind_ok h
      obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
      dsimp only at h
      split at h
      · have hv := known_reg (get_ok hv)
        refine (rel_share hv).trans (rel_change (known_share (known_reg (list_ok hc).1)) (fun w hw => known_share ?_) h)
        rcases mem_put hw with hw | rfl
        · exact known_item (list_ok hc).2 hw
        · exact hv
      · cases h
    · obtain ⟨v, hv, h⟩ := bind_ok h
      obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
      have hv := known_reg (get_ok hv)
      refine (rel_share hv).trans (rel_change (known_share (known_reg (list_ok hc).1)) (fun w hw => known_share ?_) h)
      rcases Array.mem_push.mp hw with hw | rfl
      · exact known_item (list_ok hc).2 hw
      · exact hv
    · cases h

theorem after_rel (n : Nat) (h : after m o n = .ok o') : Rel o o' := by
  induction n generalizing o with
  | zero => cases h; exact .move rfl rfl rfl
  | succ n ih =>
    obtain ⟨_, h1, h2⟩ := bind_ok h
    exact (step_rel h1).trans (ih h2)

/-! ## The others -/

/-- What others hold: each list of them is there, and has the mark, or the running task doesn't hold it. -/
def Safe (o : State) (held : Val → Prop) : Prop :=
  ∀ p, held (.ref p) → ∃ c, o.cells[p]? = some c ∧ (c.marked = true ∨ All o (· ≠ .ref p))

/-- What is in a list has the mark. For a module that passes the check, `Inv` says so. -/
def Inside (cells : Cells) : Prop := ∀ (q : Nat) c, cells[q]? = some c → ∀ v ∈ c.items, Marked cells v

theorem Rel.safe (h : Rel o o') (hs : Safe o held) : Safe o' held := fun p hp => by
  obtain ⟨c, hc, ho⟩ := hs p hp
  exact ⟨c, h.cell p c hc ho, ho.imp id fun ho => h.all _ (basic_ne p) ho fun q hq _ e => by
    cases e; exact absurd (lt_of_some hc) (Nat.not_lt.mpr hq)⟩

theorem Rel.shows (h : Rel o o') (hi : Inside o.cells) (hs : Shows o.cells v x)
    (hv : ∀ p, v = .ref p → ∃ c, o.cells[p]? = some c ∧ (c.marked = true ∨ All o (· ≠ .ref p))) : Shows o'.cells v x := by
  induction hs with
  | int => exact .int
  | list hc hn _ ih =>
    obtain ⟨d, hd, ho⟩ := hv _ rfl
    cases hc.symm.trans hd
    refine .list (h.cell _ _ hc ho) hn fun j v x hj hx => ih j v x hj hx fun p e => ?_
    obtain ⟨e', he, hm⟩ := hi _ _ hc v (Array.mem_iff_getElem?.mpr ⟨j, hj⟩) p e
    exact ⟨e', he, .inl hm⟩

/-- **Whatever a task does between two pauses, what the others hold shows the same**: each state, note, answer and register of another
task, at every moment. So a change in place is never seen outside the task that makes it. -/
theorem others_same (hs : Safe o held) (hi : Inside o.cells) (n : Nat) (h : after m o n = .ok o') :
    Safe o' held ∧ ∀ v x, held v → Shows o.cells v x → Shows o'.cells v x :=
  ⟨(after_rel n h).safe hs, fun _ _ hv hx => (after_rel n h).shows hi hx fun p e => hs p (e ▸ hv)⟩

/-- All that a task holds in registers -/
def State.Holds (o : State) (v : Val) : Prop := v ∈ o.regs ∨ ∃ w ∈ o.stack, v ∈ w.regs

/-- Each list that a task holds is there. -/
def There (o : State) : Prop := All o fun v => ∀ p, v = .ref p → p < o.cells.size

theorem Rel.there (h : Rel o o') (ht : There o) : There o' :=
  h.all _ ⟨nofun, nofun⟩
    ⟨fun v hv p e => Nat.lt_of_lt_of_le (ht.1 v hv p e) h.grows, fun w hw v hv p e => Nat.lt_of_lt_of_le (ht.2.1 w hw v hv p e) h.grows,
      fun q c hc v hv p e => Nat.lt_of_lt_of_le (ht.2.2 q c hc v hv p e) h.grows⟩
    fun _ _ h2 _ e => by cases e; exact h2

/-- **When task `b` goes on after `a`, what `a` holds is safe from `b` too.** `b` holds what it held when it paused. -/
theorem turn {a b : State} (hs : Safe a b.Holds) (ht : There a) (hi : Inside a.cells) : Safe { b with cells := a.cells } a.Holds := by
  intro p hp
  have hlt : p < a.cells.size := by
    rcases hp with hp | ⟨w, hw, hp⟩
    · exact ht.1 _ hp p rfl
    · exact ht.2.1 w hw _ hp p rfl
  refine ⟨a.cells[p], Array.getElem?_eq_getElem hlt, ?_⟩
  cases hm : a.cells[p].marked with
  | true => exact .inl rfl
  | false =>
    have none : ¬ b.Holds (.ref p) := fun hb => by
      obtain ⟨c, hc, ho⟩ := hs p hb
      cases (Array.getElem?_eq_getElem hlt).symm.trans hc
      rcases ho with ho | ho
      · rw [hm] at ho; cases ho
      · rcases hp with hp | ⟨w, hw, hp⟩
        · exact ho.1 _ hp rfl
        · exact ho.2.1 w hw _ hp rfl
    refine .inr ⟨fun v hv e => none (.inl (e ▸ hv)), fun w hw v hv e => none (.inr ⟨w, hw, e ▸ hv⟩), fun q c hc v hv e => ?_⟩
    obtain ⟨d, hd, hd'⟩ := hi q c hc v hv p e
    cases (Array.getElem?_eq_getElem hlt).symm.trans hd
    rw [hm] at hd'; cases hd'

/-- **Setting a state, making a note, giving an answer or an input: the value gets the mark, and then it's safe with the others.** -/
theorem pass_safe (hs : Safe o held) (hx : Shows o.cells v x) :
    Safe { o with cells := share o.cells v } fun w => held w ∨ w = v := by
  intro p hp
  by_cases e : v = .ref p
  · obtain ⟨c, hc, hm⟩ := share_marks hx p e
    exact ⟨c, hc, .inl hm⟩
  · obtain ⟨c, hc, ho⟩ := hs p (hp.resolve_right fun h => e h.symm)
    exact ⟨c, by simp only [share_get, hc, Option.map_some, ite_eq_right e], ho.imp id all_share.mpr⟩

/-- Reading a state, or getting an answer: the register holds a list with the mark, so all stays safe. -/
theorem take_safe (hs : Safe o held) (hm : Marked o.cells v) : Safe { o with regs := o.regs.setIfInBounds r v } held := by
  intro p hp
  obtain ⟨c, hc, ho⟩ := hs p hp
  by_cases e : v = .ref p
  · obtain ⟨d, hd, hm⟩ := hm p e
    cases hc.symm.trans hd
    exact ⟨c, hc, .inl hm⟩
  · refine ⟨c, hc, ho.imp id fun ho => ⟨fun w hw => ?_, ho.2⟩⟩
    rcases mem_put hw with hw | rfl
    · exact ho.1 w hw
    · exact e

/-! Without the mark it goes wrong: a task gives its list to a state and then changes it. The state sees that. -/

private def gives : Module :=
  { types := #[.int, .list 0], funcs := #[{ regs := #[1, 0], code := #[{ op := .Int, a := 1, k := 7 }, { op := .Push, a := 0, b := 1 }, { op := .Ret }] }] }

/-- How many items are in list 0 after two steps, when the task and a state hold it -/
private def seenBy (marked : Bool) : Option Nat :=
  match after gives { func := gives.funcs.getD 0 {}, regs := #[.ref 0, .junk], steps := 9, cells := #[{ marked, items := #[] }] } 2 with
  | .ok o => o.cells[0]?.map (·.items.size)
  | .error _ => none

#guard seenBy false == some 1
#guard seenBy true == some 0

end Drip.Share
