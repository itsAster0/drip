import Drip.ShareGood

/-! Lists and maps that states, notes and other tasks hold, in the memory of [Share](Share.lean).

One rule: **what goes from a task to a state, a note or another task gets the mark first.** Then a list without the mark belongs to
one task. `others_same` says that nothing a task does changes what the others hold, and `turn` that this is still so when another
task goes on. All of it holds for every module, also one that the check refuses. -/

namespace Drip.Share

/-- `P` holds for all values that this task can come to: its registers, those of the functions that wait, and what is in lists,
maps and the fields of records. -/
def All (o : State) (P : Val → Prop) : Prop :=
  (∀ v ∈ o.regs, P v) ∧ (∀ w ∈ o.stack, ∀ v ∈ w.regs, P v) ∧ (∀ (q : Nat) c, o.cells[q]? = some c → ∀ v ∈ c.items, P v) ∧
  ∀ row ∈ o.rows, ∀ v ∈ row, P v

/-- It says nothing about what has no list, of an optional value the same as of what is in it, and of a function value the same as
of the place that holds what it took along. -/
def Basic (P : Val → Prop) : Prop := (∀ v, v.list? = none → P v) ∧ (∀ v, P (.some v) ↔ P v) ∧ ∀ k p, P (.func k p) ↔ P (.ref p)

def Known (o : State) (v : Val) : Prop := ∀ P, Basic P → All o P → P v

/-- What some steps from `o` to `o'` leave alone. -/
structure Rel (o o' : State) : Prop where
  grows : o.cells.size ≤ o'.cells.size
  /-- It only holds what it held or what is new. -/
  all : ∀ P, Basic P → All o P → (∀ p, o.cells.size ≤ p → p < o'.cells.size → P (.ref p)) → All o' P
  /-- A list that is shared stays as it is, and so does one that the task doesn't hold. -/
  cell : ∀ (p : Nat) c, o.cells[p]? = some c → (c.owner = .shared ∨ All o (·.list? ≠ some p)) → o'.cells[p]? = some c

theorem lt_of_some {cells : Cells} (h : cells[p]? = some c) : p < cells.size := (Array.getElem?_eq_some_iff.mp h).1

theorem basic_ne (p : Nat) : Basic (·.list? ≠ some p) := ⟨fun _ h e => (by rw [h] at e; cases e), fun _ => .rfl, fun _ _ => .rfl⟩

theorem Rel.trans (h : Rel a b) (h' : Rel b c) : Rel a c where
  grows := Nat.le_trans h.grows h'.grows
  all P hb ha hn := h'.all P hb (h.all P hb ha fun p h1 h2 => hn p h1 (Nat.lt_of_lt_of_le h2 h'.grows)) fun p h1 h2 =>
    hn p (Nat.le_trans h.grows h1) h2
  cell p x hx ho := h'.cell p x (h.cell p x hx ho) (ho.imp id fun ho => h.all _ (basic_ne p) ho fun q hq _ e => by
    cases e; exact absurd (lt_of_some hx) (Nat.not_lt.mpr hq))

/-- Only registers and places in the code change. -/
theorem Rel.regs (hc : o'.cells = o.cells) (hf : o'.rows = o.rows) (hr : ∀ v ∈ o'.regs, Known o v)
    (hs : ∀ w ∈ o'.stack, ∀ v ∈ w.regs, Known o v) : Rel o o' where
  grows := by rw [hc]; exact Nat.le_refl _
  all P hb ha _ := ⟨fun v hv => hr v hv P hb ha, fun w hw v hv => hs w hw v hv P hb ha, by rw [hc]; exact ha.2.2.1,
    by rw [hf]; exact ha.2.2.2⟩
  cell p c h _ := by rw [hc]; exact h

theorem known_reg (h : v ∈ o.regs) : Known o v := fun _ _ ha => ha.1 v h
theorem known_stack (h : w ∈ o.stack) (hv : v ∈ w.regs) : Known o v := fun _ _ ha => ha.2.1 w h v hv
theorem known_item {q : Nat} {c : Cell} (h : o.cells[q]? = some c) (hv : v ∈ c.items) : Known o v := fun _ _ ha =>
  ha.2.2.1 q c h v hv
theorem known_field (h : row ∈ o.rows) (hv : v ∈ row) : Known o v := fun _ _ ha => ha.2.2.2 row h v hv
theorem known_junk : Known o .junk := fun _ hb _ => hb.1 _ rfl
theorem known_plain : Known o (.plain x) := fun _ hb _ => hb.1 _ rfl
theorem known_some : Known o (.some v) ↔ Known o v :=
  ⟨fun h P hb ha => (hb.2.1 v).mp (h P hb ha), fun h P hb ha => (hb.2.1 v).mpr (h P hb ha)⟩

theorem Rel.move (hc : o'.cells = o.cells) (hf : o'.rows = o.rows) (hr : o'.regs = o.regs) (hs : o'.stack = o.stack) : Rel o o' :=
  .regs hc hf (fun _ hv => known_reg (hr ▸ hv)) (fun _ hw _ hv => known_stack (hs ▸ hw) hv)

theorem mem_put {vs : Array Val} (h : w ∈ vs.setIfInBounds r v) : w ∈ vs ∨ w = v := by
  obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp h
  rw [Array.getElem?_setIfInBounds] at hj
  split at hj
  · split at hj
    · exact .inr (by cases hj; rfl)
    · cases hj
  · exact .inl (Array.mem_iff_getElem?.mpr ⟨j, hj⟩)

theorem put_ok {o : State} (h : o.put r v = .ok o') : o' = { o with regs := o.regs.setIfInBounds r v, pc := o.pc + 1 } := by
  unfold State.put at h
  split at h <;> cases h
  rfl

theorem rel_put {o : State} (hv : Known o v) (h : o.put r v = .ok o') : Rel o o' := by
  rw [put_ok h]
  refine .regs rfl rfl (fun w hw => ?_) fun _ hw _ hv => known_stack hw hv
  rcases mem_put hw with hw | rfl
  · exact known_reg hw
  · exact hv

/-! ## Memory -/

/-- The mark of one more place -/
def Cell.mark (c : Cell) (yes : Bool) : Cell := { c with owner := if yes then .shared else c.owner }

theorem share_get (cells : Cells) (v : Val) (q : Nat) :
    (share cells v)[q]? = (cells[q]?).map (Cell.mark · (match v with | .ref p => p == q | _ => false)) := by
  unfold share
  split
  · next p =>
    rw [Array.getElem?_modify]
    by_cases e : p = q
    · subst e; simp [Cell.mark]
    · rw [ite_eq_right e]
      have : (p == q) = false := by simpa using e
      cases cells[q]? <;> simp [Cell.mark, this]
  · next h =>
    split
    · next p => exact absurd rfl (h p)
    · cases cells[q]? <;> simp [Cell.mark]

theorem all_share {o : State} : All { o with cells := share o.cells v } P ↔ All o P := by
  refine and_congr .rfl (and_congr .rfl (and_congr ⟨fun h q c hc w hw => ?_, fun h q c hc w hw => ?_⟩ .rfl))
  · have e := share_get o.cells v q
    rw [hc, Option.map_some] at e
    exact h q _ e w hw
  · simp only [share_get] at hc
    obtain ⟨d, hd, rfl⟩ := Option.map_eq_some_iff.mp hc
    exact h q d hd w hw

theorem known_share {o : State} (h : Known o w) : Known { o with cells := share o.cells v } w :=
  fun P hb ha => h P hb (all_share.mp ha)

theorem size_share (cells : Cells) (v : Val) : (share cells v).size = cells.size := by unfold share; split <;> simp

theorem rel_share {o : State} (hv : Known o v) : Rel o { o with cells := share o.cells v } where
  grows := by simp only [size_share]; exact Nat.le_refl _
  all _ _ ha _ := all_share.mpr ha
  cell p c hc ho := by
    simp only [share_get, hc, Option.map_some]
    rcases ho with ho | ho
    · cases c; simp_all [Cell.mark]
    · split
      · next q =>
        have : (q == p) = false := by simpa using fun e : q = p => hv _ (basic_ne p) ho (e ▸ rfl)
        simp [Cell.mark, this]
      · simp [Cell.mark]

theorem rel_shares {ws vs : List Val} : ∀ {o : State}, (∀ v ∈ vs, Known o v) → (∀ w ∈ ws, Known o w) →
    Rel o { o with cells := vs.foldl share o.cells } ∧ (vs.foldl share o.cells).size = o.cells.size ∧
    ∀ w ∈ ws, Known { o with cells := vs.foldl share o.cells } w := by
  induction vs with
  | nil => exact fun _ hw => ⟨.move rfl rfl rfl rfl, rfl, hw⟩
  | cons v vs ih =>
    intro o hv hw
    have h := ih (o := { o with cells := share o.cells v }) (fun w hw => known_share (hv w (.tail _ hw))) (fun w h => known_share (hw w h))
    exact ⟨(rel_share (hv v (.head _))).trans h.1, h.2.1.trans (size_share _ _), h.2.2⟩

/-- A new list, or what a function value took along, which only the running function holds -/
theorem rel_cell {o : State} {items : Array Val} {owner keys} (hi : ∀ v ∈ items, Known o v)
    (hnew : ∀ P, Basic P → P (.ref o.cells.size) → P v)
    (h : ({ o with cells := o.cells.push { owner, keys, items } } : State).put r v = .ok o') : Rel o o' := by
  rw [put_ok h]
  refine ⟨by simp, fun P hb ha hn => ⟨fun w hw => ?_, ha.2.1, fun q c hc w hw => ?_, ha.2.2.2⟩, fun p c hc _ => ?_⟩
  · rcases mem_put hw with hw | rfl
    · exact ha.1 w hw
    · exact hnew P hb (hn _ (Nat.le_refl _) (by simp))
  · simp only [Array.getElem?_push] at hc
    split at hc
    · cases hc; exact hi w hw P hb ha
    · exact ha.2.2.1 q c hc w hw
  · simp only [Array.getElem?_push, ite_eq_right (Nat.ne_of_lt (lt_of_some hc)), hc]

theorem rel_new {o : State} {items : Array Val} {owner keys} (hi : ∀ v ∈ items, Known o v)
    (h : ({ o with cells := o.cells.push { owner, keys, items } } : State).put r (.ref o.cells.size) = .ok o') : Rel o o' :=
  rel_cell hi (fun _ _ h => h) h

theorem rel_change {o : State} {items : Array Val} (hp : Known o (.ref p)) (hi : ∀ v ∈ items, Known o v)
    (h : o.change r p items keys = .ok o') : Rel o o' := by
  unfold State.change at h
  split at h
  · cases h
  · next d hd =>
    split at h
    · next hreg =>
      have hreg : d.owner = .reg := by simpa using hreg
      rw [put_ok h]
      refine ⟨by simp, fun P hb ha _ => ⟨fun w hw => ?_, ha.2.1, fun q c hc w hw => ?_, ha.2.2.2⟩, fun q c hc ho => ?_⟩
      · rcases mem_put hw with hw | rfl
        · exact ha.1 w hw
        · exact hp P hb ha
      · simp only [Array.getElem?_setIfInBounds] at hc
        split at hc
        · split at hc
          · cases hc; exact hi w hw P hb ha
          · cases hc
        · exact ha.2.2.1 q c hc w hw
      · have : p ≠ q := by
          rintro rfl
          rcases ho with ho | ho
          · cases hd.symm.trans hc; rw [hreg] at ho; cases ho
          · exact hp _ (basic_ne p) ho rfl
        simp only [Array.getElem?_setIfInBounds, ite_eq_right this, hc]
    · obtain ⟨h1, hs, h2⟩ := rel_shares (ws := items.toList) (fun v hv => known_item hd (Array.mem_toList_iff.mp hv))
        (fun v hv => hi v (Array.mem_toList_iff.mp hv))
      rw [← Array.foldl_toList] at h
      refine h1.trans (rel_new (items := items) (r := r) (owner := .reg) (keys := keys) (fun v hv => h2 v (Array.mem_toList_iff.mpr hv)) ?_)
      simp only [hs]
      exact h

/-! ## Steps -/

theorem bind_ok {x : Run α} {f : α → Run β} (h : (x >>= f) = .ok b) : ∃ a, x = .ok a ∧ f a = .ok b := by
  cases x with
  | ok a => exact ⟨a, rfl, h⟩
  | error e => cases h

theorem sum_plain (h : sum old more less = .ok new) : ∃ x, new = .plain x := by
  unfold sum at h
  split at h
  · obtain ⟨x, _, h⟩ := bind_ok h
    cases h
    exact ⟨x, rfl⟩
  · cases h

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

theorem known_fill {vs : Array Val} (h : ∀ v ∈ vs, Known o v) : ∀ v ∈ fill vs n, Known o v := fun v hv => by
  rcases mem_fill hv with hv | rfl
  · exact h v hv
  · exact known_junk

theorem rel_steps {o : State} (h : o.useSteps n = .ok o') : Rel o o' := by
  cases steps_ok h; exact .move rfl rfl rfl rfl

theorem known_steps {o : State} (h : o.useSteps n = .ok o') (hv : Known o v) : Known o' v := by
  cases steps_ok h; exact hv

theorem known_get (h : o.get r = .ok v) : Known o v := known_reg (get_ok h)

theorem known_getD {o : State} {p : Nat} {c : Cell} (h : o.cells[p]? = some c) : Known o (c.items.getD k .junk) := by
  rw [Array.getD_eq_getD_getElem?]
  cases e : c.items[k]? with
  | none => exact known_junk
  | some v => exact known_item h (Array.mem_iff_getElem?.mpr ⟨k, e⟩)

theorem map_ok {o : State} (h : o.map r = .ok (p, c, keys)) : .ref p ∈ o.regs ∧ o.cells[p]? = some c := by
  obtain ⟨⟨q, d⟩, h1, h⟩ := bind_ok h
  dsimp only at h
  split at h <;> cases h
  exact list_ok h1

/-- A value of a record, or a zero of its own -/
theorem rel_field {o : State} (h : o.field m types k v = .ok (o1, w)) (h' : o1.put r w = .ok o') : Rel o o' := by
  unfold State.field at h
  split at h
  · obtain ⟨t, _, h⟩ := bind_ok h
    generalize m.zero t = zero at h
    cases zero <;> cases h <;> first | exact rel_new (by simp) h' | exact rel_put known_plain h'
  · next n =>
    obtain ⟨x, hx, h⟩ := bind_ok h
    cases e : o.rows[n]?.bind (·[k]?) with
    | none => rw [e] at hx; cases hx
    | some y =>
      rw [e] at hx; cases hx
      obtain ⟨row, h1, h2⟩ := Option.bind_eq_some_iff.mp e
      cases h
      have hy := known_field (Array.mem_of_getElem? h1) (Array.mem_of_getElem? h2)
      exact (rel_share hy).trans (rel_put (known_share hy) h')
  · cases h

/-- More rows, or other values in them, that the task knows -/
theorem rel_rows {o : State} {rows : Array (Array Val)} (h : ∀ row ∈ rows, ∀ v ∈ row, Known o v) : Rel o { o with rows } :=
  ⟨Nat.le_refl _, fun P hb ha _ => ⟨ha.1, ha.2.1, ha.2.2.1, fun row hr v hv => h row hr v hv P hb ha⟩, fun _ _ h _ => h⟩

set_option hygiene false in
/-- For the instructions that only read what is plain, and set a register to something plain -/
local macro "numbers" : tactic => `(tactic| repeat' first
  | exact rel_put known_plain h
  | (cases h; done)
  | (cases h; exact .move rfl rfl rfl rfl)
  | (obtain ⟨_, hs, h⟩ := bind_ok h; refine (rel_steps hs).trans ?_)
  | (obtain ⟨_, hs, h⟩ := bind_ok h; refine (rel_put known_plain hs).trans ?_)
  | obtain ⟨_, _, h⟩ := bind_ok h
  | split at h)

set_option maxHeartbeats 1000000 in
theorem step_rel (h : step m o = .ok o') : Rel o o' := by
  unfold step at h
  cases hi : o.func.code[o.pc]? with
  | none => rw [hi] at h; cases h
  | some i =>
  simp only [hi] at h
  cases hop : i.op <;> simp only [hop] at h
  case Move | MoveW =>
    obtain ⟨v, hv, h⟩ := bind_ok h
    exact (rel_share (known_get hv)).trans (rel_put (known_share (known_get hv)) h)
  case Take | TakeW | Lend | LendW =>
    obtain ⟨v, hv, h⟩ := bind_ok h
    exact rel_put (known_get hv) h
  case Some =>
    obtain ⟨v, hv, h⟩ := bind_ok h
    exact (rel_share (known_get hv)).trans (rel_put (known_some.mpr (known_share (known_get hv))) h)
  case JumpNil =>
    obtain ⟨v, hv, h⟩ := bind_ok h
    split at h
    · cases h; exact .move rfl rfl rfl rfl
    · exact rel_put (known_some.mp (known_get hv)) h
    · cases h
  case Call =>
    obtain ⟨s, hs, h⟩ := bind_ok h
    cases steps_ok hs
    split at h
    · cases h
    · split at h
      · cases h
      · obtain ⟨vs, hvs, h⟩ := bind_ok h
        cases h
        refine .regs rfl rfl (known_fill fun v hv => known_reg (span_ok hvs v hv)) fun w hw v hv => ?_
        rcases List.mem_cons.mp hw with rfl | hw
        · obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp hv
          exact known_reg (Array.mem_iff_getElem?.mpr ⟨_, get_extract hj⟩)
        · exact known_stack hw hv
  case NewF =>
    obtain ⟨⟨_, types⟩, _, h⟩ := bind_ok h
    obtain ⟨vs, hvs, h⟩ := bind_ok h
    have all : ∀ v ∈ vs.toList, Known o v := fun v hv => known_reg (span_ok hvs v (Array.mem_toList_iff.mp hv))
    rw [← Array.foldl_toList] at h
    obtain ⟨h1, hs, h2⟩ := rel_shares all all
    refine h1.trans (rel_cell (v := .func i.at o.cells.size) (owner := .shared) (keys := none)
      (fun v hv => h2 v (Array.mem_toList_iff.mpr hv)) (fun P hb hn => (hb.2.2 _ _).mpr ?_) h)
    simpa only [hs] using hn
  case CallF =>
    obtain ⟨of, _, h⟩ := bind_ok h
    split at h
    · cases h
    · next k p _ =>
      obtain ⟨g, _, h⟩ := bind_ok h
      obtain ⟨c, hc, h⟩ := bind_ok h
      have hc : o.cells[p]? = some c := by
        cases e : o.cells[p]? with
        | none => rw [e] at hc; cases hc
        | some d => rw [e] at hc; cases hc; rfl
      obtain ⟨s, hs, h⟩ := bind_ok h
      cases steps_ok hs
      split at h
      · cases h
      · obtain ⟨vs, hvs, h⟩ := bind_ok h
        cases h
        refine .regs rfl rfl (known_fill fun v hv => ?_) fun w hw v hv => ?_
        · rcases Array.mem_append.mp hv with hv | hv
          · exact known_item hc hv
          · exact known_reg (span_ok hvs v hv)
        · rcases List.mem_cons.mp hw with rfl | hw
          · obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp hv
            exact known_reg (Array.mem_iff_getElem?.mpr ⟨_, get_extract hj⟩)
          · exact known_stack hw hv
    · cases h
  case Ret =>
    obtain ⟨vs, hvs, h⟩ := bind_ok h
    unfold State.leave at h
    split at h
    · cases h
    · next f rest hs =>
      cases h
      refine .regs rfl rfl (known_fill fun v hv => ?_) fun w hw v hv => known_stack (hs ▸ .tail _ hw) hv
      rcases Array.mem_append.mp hv with hv | hv
      · exact known_stack (hs ▸ .head _) hv
      · exact known_reg (span_ok hvs v hv)
  case New =>
    obtain ⟨_, _, h⟩ := bind_ok h
    obtain ⟨vs, hvs, h⟩ := bind_ok h
    have all : ∀ v ∈ vs.toList, Known o v := fun v hv => known_reg (span_ok hvs v (Array.mem_toList_iff.mp hv))
    rw [← Array.foldl_toList] at h
    obtain ⟨h1, _, h2⟩ := rel_shares all all
    refine (h1.trans (rel_rows fun row hr v hv => ?_)).trans (rel_put known_plain h)
    rcases Array.mem_push.mp hr with hr | rfl
    · exact known_field (o := { o with cells := vs.toList.foldl share o.cells }) hr hv
    · exact h2 v (Array.mem_toList_iff.mpr hv)
  case GetF =>
    obtain ⟨_, _, h⟩ := bind_ok h
    obtain ⟨_, _, h⟩ := bind_ok h
    obtain ⟨_, h1, h⟩ := bind_ok h
    exact rel_field h1 h
  case SetF =>
    obtain ⟨v, hv, h⟩ := bind_ok h
    have hv := known_get hv
    obtain ⟨n, _, h⟩ := bind_ok h
    split at h
    · cases h
    · split at h
      · cases h
      · next old hold =>
        cases h
        obtain ⟨row0, hr0, hcol0⟩ := Option.bind_eq_some_iff.mp hold
        have hold' : Known o old := known_field (Array.mem_of_getElem? hr0) (Array.mem_of_getElem? hcol0)
        have hv' := known_share (v := old) hv
        refine (((rel_share hold').trans (rel_share hv')).trans (rel_rows fun row hr w hw => ?_)).trans (.move rfl rfl rfl rfl)
        obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp hr
        rw [Array.getElem?_modify] at hj
        split at hj
        · obtain ⟨oldRow, h1, rfl⟩ := Option.map_eq_some_iff.mp hj
          rcases mem_put hw with hw | rfl
          · exact known_share (known_share (known_field (Array.mem_of_getElem? h1) hw))
          · exact known_share hv'
        · exact known_share (known_share (known_field (Array.mem_of_getElem? hj) hw))
  case AddF =>
    obtain ⟨v, _, h⟩ := bind_ok h
    obtain ⟨n, _, h⟩ := bind_ok h
    split at h
    · cases h
    · split at h
      · cases h
      · obtain ⟨new, hnew, h⟩ := bind_ok h
        obtain ⟨x, rfl⟩ := sum_plain hnew
        cases h
        refine (rel_rows fun row hr w hw => ?_).trans (.move rfl rfl rfl rfl)
        obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp hr
        rw [Array.getElem?_modify] at hj
        split at hj
        · obtain ⟨old, h1, rfl⟩ := Option.map_eq_some_iff.mp hj
          rcases mem_put hw with hw | rfl
          · exact known_field (Array.mem_of_getElem? h1) hw
          · exact known_plain
        · exact known_field (Array.mem_of_getElem? hj) hw
  case NewL | NewM => exact rel_new (by simp) h
  case GetL =>
    obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
    obtain ⟨n, _, h⟩ := bind_ok h
    split at h
    · next k _ =>
      have hv := known_getD (k := k) (list_ok hc).2
      exact (rel_share hv).trans (rel_put (known_share hv) h)
    · cases h
  case TryL =>
    obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
    obtain ⟨n, _, h⟩ := bind_ok h
    split at h
    · exact rel_put (known_getD (list_ok hc).2) h
    · cases h; exact .move rfl rfl rfl rfl
  case GetLF =>
    obtain ⟨_, _, h⟩ := bind_ok h
    obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
    obtain ⟨n, _, h⟩ := bind_ok h
    split at h
    · obtain ⟨_, h1, h⟩ := bind_ok h
      exact rel_field h1 h
    · cases h
  case Each =>
    obtain ⟨s, hs, h⟩ := bind_ok h
    refine (rel_steps hs).trans ?_
    obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
    obtain ⟨_, _, h⟩ := bind_ok h
    obtain ⟨n, _, h⟩ := bind_ok h
    obtain ⟨s', h1, h⟩ := bind_ok h
    refine (rel_put known_plain h1).trans ?_
    split at h
    · obtain ⟨s'', h2, h⟩ := bind_ok h
      cases h
      refine (rel_put ?_ h2).trans (.move rfl rfl rfl rfl)
      cases put_ok h1
      exact known_getD (list_ok hc).2
    · cases h; exact .move rfl rfl rfl rfl
  case SetL =>
    obtain ⟨n, _, h⟩ := bind_ok h
    obtain ⟨v, hv, h⟩ := bind_ok h
    obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
    have hv := known_get hv
    split at h
    · refine (rel_share hv).trans (rel_change (known_share (known_reg (list_ok hc).1)) (fun w hw => known_share ?_) h)
      rcases mem_put hw with hw | rfl
      · exact known_item (list_ok hc).2 hw
      · exact hv
    · cases h
  case Push =>
    obtain ⟨v, hv, h⟩ := bind_ok h
    obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
    have hv := known_get hv
    refine (rel_share hv).trans (rel_change (known_share (known_reg (list_ok hc).1)) (fun w hw => known_share ?_) h)
    rcases Array.mem_push.mp hw with hw | rfl
    · exact known_item (list_ok hc).2 hw
    · exact hv
  case Insert =>
    obtain ⟨n, _, h⟩ := bind_ok h
    obtain ⟨v, hv, h⟩ := bind_ok h
    obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
    obtain ⟨s, hs, h⟩ := bind_ok h
    refine (rel_steps hs).trans ?_
    have hv := known_steps hs (known_get hv)
    split at h
    · refine (rel_share hv).trans (rel_change (known_share (known_steps hs (known_reg (list_ok hc).1)))
        (fun w hw => known_share ?_) h)
      rcases mem_insert hw with hw | rfl
      · exact known_steps hs (known_item (list_ok hc).2 hw)
      · exact hv
    · cases h
  case Append =>
    obtain ⟨⟨q, d⟩, hd, h⟩ := bind_ok h
    obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
    obtain ⟨s, hs, h⟩ := bind_ok h
    refine (rel_steps hs).trans ?_
    cases steps_ok hs
    refine rel_change (known_reg (list_ok hc).1) (fun w hw => ?_) h
    rcases Array.mem_append.mp hw with hw | hw
    · exact known_item (list_ok hc).2 hw
    · exact known_item (list_ok hd).2 hw
  case RemoveL =>
    obtain ⟨n, _, h⟩ := bind_ok h
    obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
    obtain ⟨s, hs, h⟩ := bind_ok h
    refine (rel_steps hs).trans ?_
    cases steps_ok hs
    split at h
    · exact rel_change (known_reg (list_ok hc).1) (fun w hw => known_item (list_ok hc).2 (mem_erase hw)) h
    · cases h
  case TryM =>
    obtain ⟨k, _, h⟩ := bind_ok h
    obtain ⟨⟨p, c, keys⟩, hc, h⟩ := bind_ok h
    split at h
    · exact rel_put (known_getD (map_ok hc).2) h
    · cases h; exact .move rfl rfl rfl rfl
  case SetM =>
    obtain ⟨k, _, h⟩ := bind_ok h
    obtain ⟨v, hv, h⟩ := bind_ok h
    obtain ⟨⟨p, c, keys⟩, hc, h⟩ := bind_ok h
    have hv := known_get hv
    refine (rel_share hv).trans ?_
    split at h
    · refine rel_change (known_share (known_reg (map_ok hc).1)) (fun w hw => known_share ?_) h
      rcases mem_put hw with hw | rfl
      · exact known_item (map_ok hc).2 hw
      · exact hv
    · refine rel_change (known_share (known_reg (map_ok hc).1)) (fun w hw => known_share ?_) h
      rcases Array.mem_push.mp hw with hw | rfl
      · exact known_item (map_ok hc).2 hw
      · exact hv
  case RemoveM =>
    obtain ⟨k, _, h⟩ := bind_ok h
    obtain ⟨⟨p, c, keys⟩, hc, h⟩ := bind_ok h
    obtain ⟨s, hs, h⟩ := bind_ok h
    refine (rel_steps hs).trans ?_
    cases steps_ok hs
    split at h
    · exact rel_change (known_reg (map_ok hc).1) (fun w hw => known_item (map_ok hc).2 (mem_erase hw)) h
    · exact rel_put (known_reg (map_ok hc).1) h
  case SortL =>
    obtain ⟨_, _, h⟩ := bind_ok h
    obtain ⟨s, hs, h⟩ := bind_ok h
    refine (rel_steps hs).trans (rel_new (fun v hv => ?_) h)
    obtain ⟨_, _, rfl⟩ := Array.mem_map.mp hv
    exact known_plain
  case SplitT =>
    obtain ⟨_, _, h⟩ := bind_ok h
    obtain ⟨_, _, h⟩ := bind_ok h
    obtain ⟨s, hs, h⟩ := bind_ok h
    refine (rel_steps hs).trans (rel_new (fun v hv => ?_) h)
    obtain ⟨_, _, rfl⟩ := Array.mem_map.mp hv
    exact known_plain
  case CodesT =>
    obtain ⟨_, _, h⟩ := bind_ok h
    obtain ⟨s, hs, h⟩ := bind_ok h
    refine (rel_steps hs).trans (rel_new (fun v hv => ?_) h)
    obtain ⟨_, _, rfl⟩ := Array.mem_map.mp hv
    exact known_plain
  all_goals numbers

theorem after_rel (n : Nat) (h : after m o n = .ok o') : Rel o o' := by
  induction n generalizing o with
  | zero => cases h; exact .move rfl rfl rfl rfl
  | succ n ih =>
    obtain ⟨_, h1, h2⟩ := bind_ok h
    exact (step_rel h1).trans (ih h2)

/-! ## The others -/

/-- What others hold: each list of them is there, and is shared, or the running task doesn't hold it. -/
def Safe (o : State) (held : Val → Prop) : Prop :=
  ∀ v p, held v → v.list? = some p → ∃ c, o.cells[p]? = some c ∧ (c.owner = .shared ∨ All o (·.list? ≠ some p))

/-- What is in a list or a map is shared. For a module that passes the check, `Together` says so. -/
def Inside (o : State) : Prop :=
  ∀ (q : Nat) c, o.cells[q]? = some c → ∀ v ∈ c.items, Marked o.cells v

theorem together_inside (h : Together m o s) : Inside o := by
  obtain ⟨_, _, _, _, _, _, _, _, _, h, _, _⟩ := h
  exact h.inside

theorem Rel.safe (h : Rel o o') (hs : Safe o held) : Safe o' held := fun v p hv hp => by
  obtain ⟨c, hc, ho⟩ := hs v p hv hp
  exact ⟨c, h.cell p c hc ho, ho.imp id fun ho => h.all _ (basic_ne p) ho fun q hq _ e => by
    cases e; exact absurd (lt_of_some hc) (Nat.not_lt.mpr hq)⟩

theorem Rel.shows (h : Rel o o') (hi : Inside o) (hs : Shows o.cells v x)
    (hv : ∀ p, v.list? = some p → ∃ c, o.cells[p]? = some c ∧ (c.owner = .shared ∨ All o (·.list? ≠ some p))) :
    Shows o'.cells v x := by
  induction hs with
  | plain hx => exact .plain hx
  | opt hm _ ih =>
    refine .opt (fun p e => ?_) (ih hv)
    obtain ⟨c, hc, hm⟩ := hm p e
    exact ⟨c, h.cell p c hc (.inl hm), hm⟩
  | ref hc hp hn _ ih =>
    obtain ⟨d, hd, ho⟩ := hv _ rfl
    cases hc.symm.trans hd
    refine .ref (h.cell _ _ hc ho) hp hn fun j v x hj hx => ih j v x hj hx fun p e => ?_
    obtain ⟨e', he, hm⟩ := hi _ _ hc v (Array.mem_iff_getElem?.mpr ⟨j, hj⟩) p e
    exact ⟨e', he, .inl hm⟩
  | func hc hmark hn _ ih =>
    refine .func (h.cell _ _ hc (.inl hmark)) hmark hn fun j v x hj hx => ih j v x hj hx fun p e => ?_
    obtain ⟨e', he, hm⟩ := hi _ _ hc v (Array.mem_iff_getElem?.mpr ⟨j, hj⟩) p e
    exact ⟨e', he, .inl hm⟩

/-- **Whatever a task does between two pauses, what the others hold shows the same**: each state, note, answer and register of another
task, at every moment. So a change in place is never seen outside the task that makes it. A record shows its number here: all who
hold it see its new fields, as they should. -/
theorem others_same (hs : Safe o held) (hi : Inside o) (n : Nat) (h : after m o n = .ok o') :
    Safe o' held ∧ ∀ v x, held v → Shows o.cells v x → Shows o'.cells v x :=
  ⟨(after_rel n h).safe hs, fun v _ hv hx => (after_rel n h).shows hi hx fun p e => hs v p hv e⟩

/-- All that a task holds in registers -/
def State.Holds (o : State) (v : Val) : Prop := v ∈ o.regs ∨ ∃ w ∈ o.stack, v ∈ w.regs

/-- Each list that a task holds is there. -/
def There (o : State) : Prop := All o fun v => ∀ p, v.list? = some p → p < o.cells.size

theorem Rel.there (h : Rel o o') (ht : There o) : There o' :=
  h.all _ ⟨fun _ h _ e => (by rw [h] at e; cases e), fun _ => .rfl, fun _ _ => .rfl⟩
    ⟨fun v hv p e => Nat.lt_of_lt_of_le (ht.1 v hv p e) h.grows, fun w hw v hv p e => Nat.lt_of_lt_of_le (ht.2.1 w hw v hv p e) h.grows,
      fun q c hc v hv p e => Nat.lt_of_lt_of_le (ht.2.2.1 q c hc v hv p e) h.grows,
      fun row hr v hv p e => Nat.lt_of_lt_of_le (ht.2.2.2 row hr v hv p e) h.grows⟩
    fun _ _ h2 _ e => by cases e; exact h2

/-- What is in record fields is either shared or field-owned (never register-owned). -/
def FieldsSafe (o : State) : Prop :=
  ∀ row ∈ o.rows, ∀ v ∈ row, ∀ p c, v.list? = some p → o.cells[p]? = some c → c.owner ≠ .reg

/-- **When task `b` goes on after `a`, what `a` holds is safe from `b` too.** `b` holds what it held when it paused. -/
theorem turn {a b : State} (hs : Safe a b.Holds) (ht : There a) (hi : Inside a) (hf : FieldsSafe a)
    (hown : ∀ v p c, a.Holds v → v.list? = some p → a.cells[p]? = some c → c.owner = .reg ∨ c.owner = .shared) :
    Safe { b with cells := a.cells, rows := a.rows } a.Holds := by
  intro u p hu hp
  have hlt : p < a.cells.size := by
    rcases hu with hu | ⟨w, hw, hu⟩
    · exact ht.1 _ hu p hp
    · exact ht.2.1 w hw _ hu p hp
  refine ⟨a.cells[p], Array.getElem?_eq_getElem hlt, ?_⟩
  rcases hown u p a.cells[p] hu hp (Array.getElem?_eq_getElem hlt) with hm | hm
  · have none : ∀ v, b.Holds v → v.list? ≠ some p := fun v hb e => by
      obtain ⟨c, hc, ho⟩ := hs v p hb e
      cases (Array.getElem?_eq_getElem hlt).symm.trans hc
      rcases ho with ho | ho
      · rw [hm] at ho; cases ho
      · rcases hu with hu | ⟨w, hw, hu⟩
        · exact ho.1 _ hu hp
        · exact ho.2.1 w hw _ hu hp
    have bare : ∀ v, Marked a.cells v → v.list? ≠ some p := fun v hv =>
      marked_other ⟨_, Array.getElem?_eq_getElem hlt, hm⟩ hv
    exact .inr ⟨fun v hv => none v (.inl hv), fun w hw v hv => none v (.inr ⟨w, hw, hv⟩),
      fun q c hc v hv => bare v (hi q c hc v hv), fun row hr v hv e =>
      hf row hr v hv p a.cells[p] e (Array.getElem?_eq_getElem hlt) hm⟩
  · exact .inl hm

/-- **Setting a state, making a note, giving an answer or an input: the value gets the mark, and then it's safe with the others.** -/
theorem pass_safe (hs : Safe o held) (hx : Shows o.cells v x) :
    Safe { o with cells := share o.cells v } fun w => held w ∨ w = v := by
  intro w p hw hp
  rcases hw with hw | rfl
  · obtain ⟨c, hc, ho⟩ := hs w p hw hp
    exact ⟨_, by simp only [share_get, hc, Option.map_some]; rfl, ho.imp (fun hm => by simp [Cell.mark, hm]) all_share.mpr⟩
  · obtain ⟨c, hc, hm⟩ := share_marks hx p hp
    exact ⟨c, hc, .inl hm⟩

/-- Reading a state, or getting an answer: the register holds a list with the mark, so all stays safe. -/
theorem take_safe (hs : Safe o held) (hm : Marked o.cells v) : Safe { o with regs := o.regs.setIfInBounds r v } held := by
  intro u p hu hp
  obtain ⟨c, hc, ho⟩ := hs u p hu hp
  by_cases e : v.list? = some p
  · obtain ⟨d, hd, hm⟩ := hm p e
    cases hc.symm.trans hd
    exact ⟨c, hc, .inl hm⟩
  · refine ⟨c, hc, ho.imp id fun ho => ⟨fun w hw => ?_, ho.2⟩⟩
    rcases mem_put hw with hw | rfl
    · exact ho.1 w hw
    · exact e

/-! ## In-place mutation of fields and states with other tasks, states and notes -/

theorem rel_changeField {o : State} {items : Array Val} (hi : ∀ v ∈ items, Known o v)
    (h : o.changeField row k kept items keys = .ok o') : Rel o o' := by
  unfold State.changeField at h
  cases hrow : o.rows[row]?.bind (·[k]?) with
  | none => rw [hrow] at h; cases h
  | some old =>
    rw [hrow] at h
    cases old with
    | ref p =>
      dsimp only at h
      cases hd : o.cells[p]? with
      | none => rw [hd] at h; cases h
      | some d =>
        rw [hd] at h
        dsimp only at h
        obtain ⟨row0, hr0, hcol0⟩ := Option.bind_eq_some_iff.mp hrow
        have hp : Known o (.ref p) := known_field (Array.mem_of_getElem? hr0) (Array.mem_of_getElem? hcol0)
        split at h
        · next hcond =>
          simp only [Bool.and_eq_true, Bool.not_eq_true', beq_iff_eq] at hcond
          cases h
          refine ⟨by simp, fun P hb ha _ => ⟨ha.1, ha.2.1, fun q c hc w hw => ?_, ha.2.2.2⟩, fun q c hc ho => ?_⟩
          · simp only [Array.getElem?_setIfInBounds] at hc
            split at hc
            · split at hc
              · cases hc; exact hi w hw P hb ha
              · cases hc
            · exact ha.2.2.1 q c hc w hw
          · have : p ≠ q := by
              rintro rfl
              rcases ho with ho | ho
              · cases hd.symm.trans hc; rw [hcond.2] at ho; cases ho
              · exact hp _ (basic_ne p) ho rfl
            simp only [Array.getElem?_setIfInBounds, ite_eq_right this, hc]
        · cases h
          have hsh := rel_share hp
          obtain ⟨h1, hs, h2⟩ := rel_shares (o := { o with cells := share o.cells (.ref p) }) (ws := items.toList)
            (fun v hv => known_share (known_item hd (Array.mem_toList_iff.mp hv)))
            (fun v hv => known_share (hi v (Array.mem_toList_iff.mp hv)))
          have hsz : (d.items.toList.foldl share (share o.cells (.ref p))).size = o.cells.size :=
            hs.trans (size_share _ _)
          rw [← Array.foldl_toList]
          refine (hsh.trans h1).trans ?_
          refine ⟨by simp, fun P hb ha hn => ⟨ha.1, ha.2.1, fun q c hc w hw => ?_, fun r hr w hw => ?_⟩, fun q c hc _ => ?_⟩
          · simp only [Array.getElem?_push] at hc
            split at hc
            · cases hc; exact h2 w (Array.mem_toList_iff.mpr hw) P hb ha
            · exact ha.2.2.1 q c hc w hw
          · obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp hr
            rw [Array.getElem?_modify] at hj
            split at hj
            · obtain ⟨r0, h1', rfl⟩ := Option.map_eq_some_iff.mp hj
              rcases mem_put hw with hw | rfl
              · exact ha.2.2.2 r0 (Array.mem_of_getElem? h1') w hw
              · rw [← hsz]; exact hn _ (Nat.le_refl _) (by simp)
            · exact ha.2.2.2 r (Array.mem_of_getElem? hj) w hw
          · simp only [Array.getElem?_push, ite_eq_right (Nat.ne_of_lt (lt_of_some hc)), hc]
    | _ => cases h

theorem fieldList_ok {o : State} (h : o.fieldList row k = .ok (p, c)) :
    Known o (.ref p) ∧ o.cells[p]? = some c := by
  unfold State.fieldList at h
  cases hrow : o.rows[row]?.bind (·[k]?) with
  | none => rw [hrow] at h; cases h
  | some old =>
    rw [hrow] at h
    cases old with
    | ref q =>
      dsimp only at h
      cases hc : o.cells[q]? with
      | none => rw [hc] at h; cases h
      | some d =>
        rw [hc] at h; cases h
        obtain ⟨row0, hr0, hcol0⟩ := Option.bind_eq_some_iff.mp hrow
        exact ⟨known_field (Array.mem_of_getElem? hr0) (Array.mem_of_getElem? hcol0), hc⟩
    | _ => cases h

theorem fieldMap_ok {o : State} (h : o.fieldMap row k = .ok (p, c, keys)) :
    Known o (.ref p) ∧ o.cells[p]? = some c := by
  obtain ⟨⟨q, d⟩, h1, h⟩ := bind_ok h
  dsimp only at h
  split at h <;> cases h
  exact fieldList_ok h1

/-- **An atomic in-place mutation of a record field leaves all states, notes, answers and other tasks showing the exact same values.** -/
theorem mutField_rel (h : o.mutField rec k kept op = .ok o') : Rel o o' := by
  unfold State.mutField at h
  obtain ⟨n, _, h⟩ := bind_ok h
  cases n with
  | zero => cases h
  | succ row =>
    cases op with
    | setL idx val =>
      obtain ⟨_, _, h⟩ := bind_ok h
      obtain ⟨v, hv, h⟩ := bind_ok h
      obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
      have hv := known_get hv
      dsimp only at h
      split at h
      · refine (rel_share hv).trans (rel_changeField (fun w hw => known_share ?_) h)
        rcases mem_put hw with hw | rfl
        · exact known_item (fieldList_ok hc).2 hw
        · exact hv
      · cases h
    | push val =>
      obtain ⟨v, hv, h⟩ := bind_ok h
      obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
      have hv := known_get hv
      refine (rel_share hv).trans (rel_changeField (fun w hw => known_share ?_) h)
      rcases Array.mem_push.mp hw with hw | rfl
      · exact known_item (fieldList_ok hc).2 hw
      · exact hv
    | insert idx val =>
      obtain ⟨_, _, h⟩ := bind_ok h
      obtain ⟨v, hv, h⟩ := bind_ok h
      obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
      obtain ⟨s, hs, h⟩ := bind_ok h
      refine (rel_steps hs).trans ?_
      have hv := known_steps hs (known_get hv)
      split at h
      · refine (rel_share hv).trans (rel_changeField (fun w hw => known_share ?_) h)
        rcases mem_insert hw with hw | rfl
        · exact known_steps hs (known_item (fieldList_ok hc).2 hw)
        · exact hv
      · cases h
    | append other =>
      obtain ⟨⟨q, d⟩, hd, h⟩ := bind_ok h
      obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
      obtain ⟨s, hs, h⟩ := bind_ok h
      refine (rel_steps hs).trans ?_
      cases steps_ok hs
      split at h
      · cases h
        cases kept with
        | false => exact .move rfl rfl rfl rfl
        | true => exact rel_share (fieldList_ok hc).1
      · refine rel_changeField (fun w hw => ?_) h
        rcases Array.mem_append.mp hw with hw | hw
        · exact known_item (fieldList_ok hc).2 hw
        · exact known_item (list_ok hd).2 hw
    | removeL idx =>
      obtain ⟨_, _, h⟩ := bind_ok h
      obtain ⟨⟨p, c⟩, hc, h⟩ := bind_ok h
      obtain ⟨s, hs, h⟩ := bind_ok h
      refine (rel_steps hs).trans ?_
      cases steps_ok hs
      split at h
      · exact rel_changeField (fun w hw => known_item (fieldList_ok hc).2 (mem_erase hw)) h
      · cases h
    | setM key val =>
      obtain ⟨_, _, h⟩ := bind_ok h
      obtain ⟨v, hv, h⟩ := bind_ok h
      obtain ⟨⟨p, c, keys⟩, hc, h⟩ := bind_ok h
      have hv := known_get hv
      dsimp only at h
      refine (rel_share hv).trans ?_
      split at h
      · refine rel_changeField (fun w hw => known_share ?_) h
        rcases mem_put hw with hw | rfl
        · exact known_item (fieldMap_ok hc).2 hw
        · exact hv
      · refine rel_changeField (fun w hw => known_share ?_) h
        rcases Array.mem_push.mp hw with hw | rfl
        · exact known_item (fieldMap_ok hc).2 hw
        · exact hv
    | removeM key =>
      obtain ⟨_, _, h⟩ := bind_ok h
      obtain ⟨⟨p, c, keys⟩, hc, h⟩ := bind_ok h
      obtain ⟨s, hs, h⟩ := bind_ok h
      refine (rel_steps hs).trans ?_
      cases steps_ok hs
      split at h
      · exact rel_changeField (fun w hw => known_item (fieldMap_ok hc).2 (mem_erase hw)) h
      · cases h
        cases kept with
        | false => exact .move rfl rfl rfl rfl
        | true => exact rel_share (fieldMap_ok hc).1

theorem mutField_others (hs : Safe o held) (hi : Inside o) (h : o.mutField rec k kept op = .ok o') :
    Safe o' held ∧ ∀ v x, held v → Shows o.cells v x → Shows o'.cells v x :=
  ⟨(mutField_rel h).safe hs, fun v _ hv hx => (mutField_rel h).shows hi hx fun p e => hs v p hv e⟩

/-! ## States owned in place -/

/-- A value in state `(scope, slot)` is either shared, or owned solely by that state and not held by the running task `o`. -/
def StateVal (o : State) (scope slot : Nat) (v : Val) : Prop :=
  Marked o.cells v ∨ ∃ p c, v = .ref p ∧ o.cells[p]? = some c ∧ c.owner = .state scope slot ∧ All o (·.list? ≠ some p)

/-- Every state slot satisfies `StateVal`. -/
def StatesGood (o : State) (states : Nat → Nat → Val) : Prop :=
  ∀ scope slot, StateVal o scope slot (states scope slot)

/-- Notes, answers and other tasks never hold a cell owned by any state. -/
def OthersSafe (o : State) (held : Val → Prop) : Prop :=
  ∀ v p, held v → v.list? = some p → ∃ c, o.cells[p]? = some c ∧
    (c.owner = .shared ∨ (All o (·.list? ≠ some p) ∧ ∀ scope slot, c.owner ≠ .state scope slot))

theorem Rel.statesGood (h : Rel o o') (hst : StatesGood o states) : StatesGood o' states := fun scope slot => by
  rcases hst scope slot with hm | ⟨p, c, hv, hc, ho, hall⟩
  · exact .inl fun p e => by
      obtain ⟨c, hc, hsh⟩ := hm p e
      exact ⟨c, h.cell p c hc (.inl hsh), hsh⟩
  · refine .inr ⟨p, c, hv, h.cell p c hc (.inr hall), ho, ?_⟩
    exact h.all _ (basic_ne p) hall fun q hq _ e => by
      cases e; exact absurd (lt_of_some hc) (Nat.not_lt.mpr hq)

theorem Rel.states_shows (h : Rel o o') (hi : Inside o) (hst : StatesGood o states)
    (hx : Shows o.cells (states scope slot) x) : Shows o'.cells (states scope slot) x :=
  h.shows hi hx fun p e => by
    rcases hst scope slot with hm | ⟨q, c, hv, hc, _, hall⟩
    · obtain ⟨c, hc, hsh⟩ := hm p e; exact ⟨c, hc, .inl hsh⟩
    · rw [hv] at e; cases e; exact ⟨c, hc, .inr hall⟩

theorem StateVal.keep_share {o : State} (hv : StateVal o scope slot w) :
    StateVal { o with cells := share o.cells u } scope slot w := by
  rcases hv with hm | ⟨p, c, rfl, hc, ho, hall⟩
  · exact .inl (hm.keep keeps_share)
  · obtain ⟨c', hc', _, hm'⟩ := keeps_share (v := u) p c hc
    rcases hm' with hm' | hm'
    · exact .inr ⟨p, c', rfl, hc', hm'.trans ho, all_share.mpr hall⟩
    · exact .inl fun q e => by cases e; exact ⟨c', hc', hm'⟩

theorem OthersSafe.keep_share {o : State} (hs : OthersSafe o held) :
    OthersSafe { o with cells := share o.cells u } held := fun v p hv hp => by
  obtain ⟨c, hc, ho⟩ := hs v p hv hp
  obtain ⟨c', hc', _, hm'⟩ := keeps_share (v := u) p c hc
  rcases hm' with hm' | hm'
  · exact ⟨c', hc', ho.imp (hm'.trans ·) fun ⟨ha, hns⟩ => ⟨all_share.mpr ha, fun sc sl e => hns sc sl (hm'.symm.trans e)⟩⟩
  · exact ⟨c', hc', .inl hm'⟩

/-- **Reading a state (`GetS`)**: marks the value shared, so any subsequent in-place mutation of the state copies instead of
changing the register, and all states, notes and other tasks stay safe. -/
theorem getState_safe (hst : StatesGood o states) (hs : OthersSafe o held) (hsh : Shows o.cells (states scope slot) x) :
    let o' := { o with cells := share o.cells (states scope slot) }
    StatesGood o' states ∧ OthersSafe o' held ∧ Marked o'.cells (states scope slot) ∧
      Shows o'.cells (states scope slot) x :=
  ⟨fun sc sl => (hst sc sl).keep_share, hs.keep_share, share_marks hsh, hsh.keep keeps_share⟩

/-- **Writing a state (`SetS`)**: marks both the old value (which may go to a note) and the new value shared. -/
theorem setState_safe (hst : StatesGood o states) (hs : OthersSafe o held)
    (hold : Shows o.cells (states scope slot) old_x) (hnew : Shows o.cells v new_x) :
    let cells' := share (share o.cells (states scope slot)) v
    let o' := { o with cells := cells' }
    let states' := fun sc sl => if sc = scope ∧ sl = slot then v else states sc sl
    StatesGood o' states' ∧ OthersSafe o' (fun w => held w ∨ w = states scope slot) ∧
      Shows cells' (states scope slot) old_x ∧ Shows cells' v new_x := by
  dsimp only
  have k1 : Keeps o.cells (share o.cells (states scope slot)) := keeps_share
  have k2 : Keeps (share o.cells (states scope slot)) (share (share o.cells (states scope slot)) v) := keeps_share
  have k := k1.trans k2
  refine ⟨fun sc sl => ?_, fun w p hw hp => ?_, hold.keep k, hnew.keep k⟩
  · dsimp only
    split
    · exact .inl (share_marks (hnew.keep k1))
    · exact ((hst sc sl).keep_share).keep_share
  · rcases hw with hw | rfl
    · exact (hs.keep_share.keep_share) w p hw hp
    · obtain ⟨c, hc, hsh⟩ := (share_marks hold).keep k2 p hp
      exact ⟨c, hc, .inl hsh⟩

/-- **Mutating a state in place (`changeState`)**: when only `(scope, slot)` owns its list or map and no undo note keeps it
(`kept = false`), mutating in place leaves every other state, every note, every other task, and everything in the running task
showing the exact same values; when `kept = true` or shared, it copies and marks the old value shared for the undo note. -/
theorem changeState_safe (hst : StatesGood o states) (hs : OthersSafe o held) (ht : There o) (hi : Inside o)
    (hold : Shows o.cells (states scope slot) old_x)
    (hitems : ∀ v ∈ ys, Marked o.cells v) (hp : new_x.parts = some (keys, xs)) (hx : ShowsAll o.cells ys xs)
    (hch : changeState o.cells scope slot (states scope slot) kept ys keys = some (cells', v')) :
    let o' := { o with cells := cells' }
    let states' := fun sc sl => if sc = scope ∧ sl = slot then v' else states sc sl
    StatesGood o' states' ∧
    OthersSafe o' (if kept then fun w => held w ∨ w = states scope slot else held) ∧
    There o' ∧
    Inside o' ∧
    Shows cells' v' new_x ∧
    (∀ sc sl x, (sc ≠ scope ∨ sl ≠ slot) → Shows o.cells (states sc sl) x → Shows cells' (states' sc sl) x) ∧
    (∀ v x, held v → Shows o.cells v x → Shows cells' v x) ∧
    (∀ v x, Known o v → Shows o.cells v x → Shows cells' v x) ∧
    (kept = true → Marked cells' (states scope slot) ∧ Shows cells' (states scope slot) old_x) := by
  unfold changeState at hch
  cases he : states scope slot with
  | ref p =>
    rw [he] at hch
    dsimp only at hch
    cases hc : o.cells[p]? with
    | none => rw [hc] at hch; cases hch
    | some c =>
      rw [hc] at hch
      dsimp only at hch
      split at hch
      · next hcond =>
        simp only [Bool.and_eq_true, Bool.not_eq_true', beq_iff_eq] at hcond
        obtain ⟨hkept, hown⟩ := hcond
        cases hch
        have hlt := (Array.getElem?_eq_some_iff.mp hc).1
        have hb : ∃ c, o.cells[p]? = some c ∧ c.owner ≠ .shared := ⟨c, hc, by rw [hown]; intro e; cases e⟩
        have hall : All o (·.list? ≠ some p) := by
          rcases hst scope slot with hm | ⟨q, d, hq, hd, _, ha⟩
          · rw [he] at hm; obtain ⟨d, hd, hsh⟩ := hm p rfl; rw [hc] at hd; cases hd; rw [hown] at hsh; cases hsh
          · rw [he] at hq; cases hq; exact ha
        have hall' : All { o with cells := o.cells.setIfInBounds p { c with keys, items := ys } } (·.list? ≠ some p) :=
          ⟨hall.1, hall.2.1, fun q d hd w hw => by
            rw [Array.getElem?_setIfInBounds] at hd
            split at hd
            · cases hd; exact not_shared_other hb (hitems w hw)
            · exact hall.2.2.1 q d hd w hw, hall.2.2.2⟩
        have hthere' : There { o with cells := o.cells.setIfInBounds p { c with keys, items := ys } } := by
          refine ⟨fun v hv q e => by simpa using ht.1 v hv q e, fun w hw v hv q e => by simpa using ht.2.1 w hw v hv q e,
            fun q d hd v hv r e => ?_, fun row hr v hv q e => by simpa using ht.2.2.2 row hr v hv q e⟩
          rw [Array.getElem?_setIfInBounds] at hd
          split at hd
          · cases hd
            obtain ⟨e', he', _⟩ := hitems v hv r e
            simpa using lt_of_some he'
          · simpa using ht.2.2.1 q d hd v hv r e
        have hinside' : Inside { o with cells := o.cells.setIfInBounds p { c with keys, items := ys } } := fun q d hd w hw => by
          rw [Array.getElem?_setIfInBounds] at hd
          split at hd
          · cases hd; exact (hitems w hw).other_unshared hb
          · exact (hi q d hd w hw).other_unshared hb
        have hotherState : ∀ sc sl, (sc ≠ scope ∨ sl ≠ slot) →
            states sc sl ≠ .ref p ∧ StateVal { o with cells := o.cells.setIfInBounds p { c with keys, items := ys } } sc sl (states sc sl) := by
          intro sc sl hne
          rcases hst sc sl with hm | ⟨q, d, hq, hd, hdo, ha⟩
          · exact ⟨not_shared_ne hb hm, .inl (hm.other_unshared hb)⟩
          · have hpq : p ≠ q := fun e => by
              subst e; rw [hc] at hd; cases hd; rw [hown] at hdo; cases hdo
              rcases hne with h1 | h2 <;> exact absurd rfl (by assumption)
            refine ⟨fun e => hpq (by rw [hq] at e; cases e; rfl),
              .inr ⟨q, d, hq, by simpa only [Array.getElem?_setIfInBounds, hpq, ite_false] using hd, hdo,
                ⟨ha.1, ha.2.1, fun r e he' w hw => ?_, ha.2.2.2⟩⟩⟩
            rw [Array.getElem?_setIfInBounds] at he'
            split at he'
            · cases he'
              exact not_shared_other ⟨d, hd, by rw [hdo]; intro e; cases e⟩ (hitems w hw)
            · exact ha.2.2.1 r e he' w hw
        refine ⟨fun sc sl => ?_, ?_, hthere', hinside', ?_, fun sc sl x hne hx' => ?_, fun v x hv hx' => ?_,
          fun v x hk hx' => ?_, fun ht' => by rw [hkept] at ht'; cases ht'⟩
        · dsimp only
          split
          · next h => obtain ⟨rfl, rfl⟩ := h; exact .inr ⟨p, { c with keys, items := ys }, rfl, by simp [hlt], hown, hall'⟩
          · next h =>
            have hne : sc ≠ scope ∨ sl ≠ slot := by
              by_cases h1 : sc = scope
              · exact .inr fun h2 => h ⟨h1, h2⟩
              · exact .inl h1
            exact (hotherState sc sl hne).2
        · simp only [hkept, Bool.false_eq_true, ite_false]
          intro v q hv hq
          obtain ⟨d, hd, ho⟩ := hs v q hv hq
          have hpq : p ≠ q := fun e => by
            subst e; rw [hc] at hd; cases hd
            rcases ho with hsh | ⟨_, hns⟩
            · rw [hown] at hsh; cases hsh
            · exact hns scope slot hown
          refine ⟨d, by simpa only [Array.getElem?_setIfInBounds, hpq, ite_false] using hd, ?_⟩
          rcases ho with hsh | ⟨ha, hns⟩
          · exact .inl hsh
          · by_cases hdsh : d.owner = .shared
            · exact .inl hdsh
            · refine .inr ⟨⟨ha.1, ha.2.1, fun r e he' w hw => ?_, ha.2.2.2⟩, hns⟩
              rw [Array.getElem?_setIfInBounds] at he'
              split at he'
              · cases he'
                exact not_shared_other ⟨d, hd, hdsh⟩ (hitems w hw)
              · exact ha.2.2.1 r e he' w hw
        · refine .ref (c := { c with keys, items := ys }) (by simp [hlt]) hp hx.1 fun j w y hw hy => ?_
          exact (hx.2 j w y hw hy).other_unshared hi hb (not_shared_ne hb (hitems w (Array.mem_of_getElem? hw)))
        · dsimp only
          have hne' : ¬ (sc = scope ∧ sl = slot) := fun ⟨h1, h2⟩ => hne.elim (· h1) (· h2)
          simp only [hne', ite_false]
          exact hx'.other_unshared hi hb (hotherState sc sl hne).1
        · have hne : v ≠ .ref p := fun e => by
            subst e
            obtain ⟨d, hd, ho⟩ := hs (.ref p) p hv rfl
            rw [hc] at hd; cases hd
            rcases ho with hsh | ⟨_, hns⟩
            · rw [hown] at hsh; cases hsh
            · exact hns scope slot hown
          exact hx'.other_unshared hi hb hne
        · have hne : v ≠ .ref p := fun e => hk _ (basic_ne p) hall (e ▸ rfl)
          exact hx'.other_unshared hi hb hne
      · cases hch
        have hsh : Keeps o.cells (share o.cells (.ref p)) := keeps_share
        have e : c.items.foldl share (share o.cells (.ref p)) = share o.cells (.ref p) := by
          rw [← Array.foldl_toList]
          exact share_all fun w hw => (hi p c hc w (Array.mem_toList_iff.mp hw)).keep hsh
        rw [e]
        have hsz : (share o.cells (.ref p)).size = o.cells.size := size_share _ _
        have hk : Keeps o.cells ((share o.cells (.ref p)).push ⟨.state scope slot, keys, ys⟩) := hsh.trans keeps_push
        have hthere' : There { o with cells := (share o.cells (.ref p)).push ⟨.state scope slot, keys, ys⟩ } := by
          have hsz' : ((share o.cells (.ref p)).push ⟨.state scope slot, keys, ys⟩).size = o.cells.size + 1 := by
            simp [hsz]
          refine ⟨fun v hv q eq => by rw [hsz']; exact Nat.lt_succ_of_lt (ht.1 v hv q eq),
            fun w hw v hv q eq => by rw [hsz']; exact Nat.lt_succ_of_lt (ht.2.1 w hw v hv q eq),
            fun q d hd v hv r er => ?_,
            fun row hr v hv q eq => by rw [hsz']; exact Nat.lt_succ_of_lt (ht.2.2.2 row hr v hv q eq)⟩
          rw [Array.getElem?_push] at hd
          split at hd
          · cases hd
            obtain ⟨e', he', _⟩ := hitems v hv r er
            rw [hsz']; exact Nat.lt_succ_of_lt (lt_of_some he')
          · rw [share_get] at hd
            obtain ⟨e', he', rfl⟩ := Option.map_eq_some_iff.mp hd
            rw [hsz']; exact Nat.lt_succ_of_lt (ht.2.2.1 q e' he' v hv r er)
        have hinside' : Inside { o with cells := (share o.cells (.ref p)).push ⟨.state scope slot, keys, ys⟩ } := fun q d hd w hw => by
          rw [Array.getElem?_push] at hd
          split at hd
          · cases hd; exact (hitems w hw).keep hk
          · rw [share_get] at hd
            obtain ⟨e', he', rfl⟩ := Option.map_eq_some_iff.mp hd
            exact (hi q e' he' w hw).keep hk
        have hallNew : All { o with cells := (share o.cells (.ref p)).push ⟨.state scope slot, keys, ys⟩ } (·.list? ≠ some o.cells.size) := by
          refine ⟨fun v hv ev => Nat.lt_irrefl _ (ht.1 v hv _ ev),
            fun w hw v hv ev => Nat.lt_irrefl _ (ht.2.1 w hw v hv _ ev),
            fun q d hd v hv ev => ?_,
            fun row hr v hv ev => Nat.lt_irrefl _ (ht.2.2.2 row hr v hv _ ev)⟩
          rw [Array.getElem?_push] at hd
          split at hd
          · cases hd
            obtain ⟨e', he', _⟩ := hitems v hv _ ev
            exact Nat.lt_irrefl _ (lt_of_some he')
          · rw [share_get] at hd
            obtain ⟨e', he', rfl⟩ := Option.map_eq_some_iff.mp hd
            exact Nat.lt_irrefl _ (ht.2.2.1 q e' he' v hv _ ev)
        have hallKeep : ∀ {q d}, o.cells[q]? = some d → d.owner ≠ .shared → All o (·.list? ≠ some q) →
            All { o with cells := (share o.cells (.ref p)).push ⟨.state scope slot, keys, ys⟩ } (·.list? ≠ some q) := by
          intro q d hd hns ha
          refine ⟨ha.1, ha.2.1, fun r e he' w hw => ?_, ha.2.2.2⟩
          rw [Array.getElem?_push] at he'
          split at he'
          · cases he'; exact not_shared_other ⟨d, hd, hns⟩ (hitems w hw)
          · rw [share_get] at he'
            obtain ⟨e', he'', rfl⟩ := Option.map_eq_some_iff.mp he'
            exact ha.2.2.1 r e' he'' w hw
        have hmarkOld : Marked ((share o.cells (.ref p)).push ⟨.state scope slot, keys, ys⟩) (.ref p) :=
          (share_marks (he ▸ hold)).keep keeps_push
        have hnewCell : ((share o.cells (.ref p)).push ⟨.state scope slot, keys, ys⟩)[o.cells.size]? =
            some ⟨.state scope slot, keys, ys⟩ := by rw [← hsz]; simp
        refine ⟨fun sc sl => ?_, ?_, hthere', hinside', ?_, fun sc sl x hne hx' => ?_, fun v x hv hx' => hx'.keep hk,
          fun v x _ hx' => hx'.keep hk, fun _ => ⟨hmarkOld, (he ▸ hold).keep hk⟩⟩
        · dsimp only
          split
          · next h =>
            obtain ⟨rfl, rfl⟩ := h
            exact .inr ⟨o.cells.size, ⟨.state sc sl, keys, ys⟩, rfl, hnewCell, rfl, hallNew⟩
          · rcases hst sc sl with hm | ⟨q, d, hq, hd, hdo, ha⟩
            · exact .inl (hm.keep hk)
            · obtain ⟨d', hd', _, hm'⟩ := hk q d hd
              rcases hm' with hm' | hm'
              · exact .inr ⟨q, d', hq, hd', hm'.trans hdo, hallKeep hd (by rw [hdo]; intro e; cases e) ha⟩
              · exact .inl fun r er => by rw [hq] at er; cases er; exact ⟨d', hd', hm'⟩
        · have hs' : OthersSafe { o with cells := (share o.cells (.ref p)).push ⟨.state scope slot, keys, ys⟩ } held := by
            intro v q hv hq
            obtain ⟨d, hd, ho⟩ := hs v q hv hq
            obtain ⟨d', hd', _, hm'⟩ := hk q d hd
            rcases hm' with hm' | hm'
            · refine ⟨d', hd', ?_⟩
              rcases ho with hsh | ⟨ha, hns⟩
              · exact .inl (hm'.trans hsh)
              · by_cases hdsh : d.owner = .shared
                · exact .inl (hm'.trans hdsh)
                · exact .inr ⟨hallKeep hd hdsh ha, fun sc sl e => hns sc sl (hm'.symm.trans e)⟩
            · exact ⟨d', hd', .inl hm'⟩
          cases kept with
          | false => exact hs'
          | true =>
            intro v q hv hq
            rcases hv with hv | rfl
            · exact hs' v q hv hq
            · obtain ⟨d, hd, hsh'⟩ := hmarkOld q (he ▸ hq)
              exact ⟨d, hd, .inl hsh'⟩
        · exact .ref hnewCell hp hx.1 fun j w y hw hy => (hx.2 j w y hw hy).keep hk
        · dsimp only
          have hne' : ¬ (sc = scope ∧ sl = slot) := fun ⟨h1, h2⟩ => hne.elim (· h1) (· h2)
          simp only [hne', ite_false]
          exact hx'.keep hk
  | _ => rw [he] at hch; cases hch

/-! Without the mark it goes wrong: a task gives its list to a state and then changes it. The state sees that. -/

private def gives : Module :=
  { types := #[.int, .list 0], funcs := #[{ regs := #[1, 0], code := #[{ op := .Int, a := 1, k := 7 }, { op := .Push, a := 0, b := 1 }, { op := .Ret }] }] }

/-- How many items are in list 0 after two steps, when the task and a state hold it -/
private def seenBy (marked : Bool) : Option Nat :=
  match after gives { func := gives.funcs.getD 0 {}, regs := #[.ref 0, .junk], steps := 9, cells := #[{ owner := if marked then .shared else .reg, items := #[] }] } 2 with
  | .ok o => o.cells[0]?.map (·.items.size)
  | .error _ => none

#guard seenBy false == some 1
#guard seenBy true == some 0

/-! Without each rule for in-place state mutation, someone sees a change that isn't theirs:
1. If `GetS` doesn't mark a state-owned list shared, mutating the state in place changes what the register holds.
2. If `changeState` mutates in place when `kept = true`, an undo note holding the old list sees the new item.
3. If `changeState` ignores which state owns the list, mutating state `(1, 1)` changes state `(1, 0)`. -/

private def stateReadThenMut (markOnRead : Bool) : Option Nat :=
  let cells0 : Cells := #[{ owner := .state 1 0, items := #[] }]
  let cells1 := if markOnRead then share cells0 (.ref 0) else cells0
  match changeState cells1 1 0 (.ref 0) false #[.plain (.int 7)] with
  | some (cells2, _) => cells2[0]?.map (·.items.size)
  | none => none

#guard stateReadThenMut false == some 1
#guard stateReadThenMut true == some 0

private def stateNoteThenMut (kept : Bool) : Option Nat :=
  let cells0 : Cells := #[{ owner := .state 1 0, items := #[] }]
  match changeState cells0 1 0 (.ref 0) kept #[.plain (.int 7)] with
  | some (cells1, _) => cells1[0]?.map (·.items.size)
  | none => none

#guard stateNoteThenMut false == some 1
#guard stateNoteThenMut true == some 0

private def wrongStateMut : Option Nat :=
  let cells0 : Cells := #[{ owner := .state 1 0, items := #[] }]
  match changeState cells0 1 1 (.ref 0) false #[.plain (.int 7)] with
  | some (cells1, _) => cells1[0]?.map (·.items.size)
  | none => none

#guard wrongStateMut == some 0

end Drip.Share
