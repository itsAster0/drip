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
  /-- A list with the mark stays as it is, and so does one that the task doesn't hold. -/
  cell : ∀ (p : Nat) c, o.cells[p]? = some c → (c.marked = true ∨ All o (·.list? ≠ some p)) → o'.cells[p]? = some c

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
def Cell.mark (c : Cell) (yes : Bool) : Cell := { c with marked := c.marked || yes }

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
theorem rel_cell {o : State} {items : Array Val} {marked keys} (hi : ∀ v ∈ items, Known o v)
    (hnew : ∀ P, Basic P → P (.ref o.cells.size) → P v)
    (h : ({ o with cells := o.cells.push { marked, keys, items } } : State).put r v = .ok o') : Rel o o' := by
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

theorem rel_new {o : State} {items : Array Val} {marked keys} (hi : ∀ v ∈ items, Known o v)
    (h : ({ o with cells := o.cells.push { marked, keys, items } } : State).put r (.ref o.cells.size) = .ok o') : Rel o o' :=
  rel_cell hi (fun _ _ h => h) h

theorem rel_change {o : State} {items : Array Val} (hp : Known o (.ref p)) (hi : ∀ v ∈ items, Known o v)
    (h : o.change r p items keys = .ok o') : Rel o o' := by
  unfold State.change at h
  split at h
  · cases h
  · next d hd =>
    split at h
    · obtain ⟨h1, hs, h2⟩ := rel_shares (ws := items.toList) (fun v hv => known_item hd (Array.mem_toList_iff.mp hv))
        (fun v hv => hi v (Array.mem_toList_iff.mp hv))
      rw [← Array.foldl_toList] at h
      refine h1.trans (rel_new (items := items) (r := r) (marked := false) (keys := keys) (fun v hv => h2 v (Array.mem_toList_iff.mpr hv)) ?_)
      simp only [hs]
      exact h
    · next hm =>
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
          · cases hd.symm.trans hc; exact hm ho
          · exact hp _ (basic_ne p) ho rfl
        simp only [Array.getElem?_setIfInBounds, ite_eq_right this, hc]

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
      exact rel_put (known_field (Array.mem_of_getElem? h1) (Array.mem_of_getElem? h2)) h'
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
    refine h1.trans (rel_cell (v := .func i.at o.cells.size) (marked := true) (keys := none)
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
      · cases h
        refine ((rel_share hv).trans (rel_rows fun row hr w hw => ?_)).trans (.move rfl rfl rfl rfl)
        obtain ⟨j, hj⟩ := Array.mem_iff_getElem?.mp hr
        rw [Array.getElem?_modify] at hj
        split at hj
        · obtain ⟨old, h1, rfl⟩ := Option.map_eq_some_iff.mp hj
          rcases mem_put hw with hw | rfl
          · exact known_share (known_field (Array.mem_of_getElem? h1) hw)
          · exact known_share hv
        · exact known_share (known_field (Array.mem_of_getElem? hj) hw)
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

/-- What others hold: each list of them is there, and has the mark, or the running task doesn't hold it. -/
def Safe (o : State) (held : Val → Prop) : Prop :=
  ∀ v p, held v → v.list? = some p → ∃ c, o.cells[p]? = some c ∧ (c.marked = true ∨ All o (·.list? ≠ some p))

/-- What is in a list, a map or a field has the mark. For a module that passes the check, `Together` says so. -/
def Inside (o : State) : Prop :=
  (∀ (q : Nat) c, o.cells[q]? = some c → ∀ v ∈ c.items, Marked o.cells v) ∧ ∀ row ∈ o.rows, ∀ v ∈ row, Marked o.cells v

theorem together_inside (h : Together m o s) : Inside o := by
  obtain ⟨_, _, _, _, _, _, _, _, _, h, _, hr⟩ := h
  refine ⟨h.inside, fun row hrow => ?_⟩
  obtain ⟨n, hn⟩ := Array.mem_iff_getElem?.mp hrow
  exact (hr.2 n row _ hn (Array.getElem?_eq_getElem (hr.1 ▸ (Array.getElem?_eq_some_iff.mp hn).1))).2

theorem Rel.safe (h : Rel o o') (hs : Safe o held) : Safe o' held := fun v p hv hp => by
  obtain ⟨c, hc, ho⟩ := hs v p hv hp
  exact ⟨c, h.cell p c hc ho, ho.imp id fun ho => h.all _ (basic_ne p) ho fun q hq _ e => by
    cases e; exact absurd (lt_of_some hc) (Nat.not_lt.mpr hq)⟩

theorem Rel.shows (h : Rel o o') (hi : Inside o) (hs : Shows o.cells v x)
    (hv : ∀ p, v.list? = some p → ∃ c, o.cells[p]? = some c ∧ (c.marked = true ∨ All o (·.list? ≠ some p))) :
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
    obtain ⟨e', he, hm⟩ := hi.1 _ _ hc v (Array.mem_iff_getElem?.mpr ⟨j, hj⟩) p e
    exact ⟨e', he, .inl hm⟩
  | func hc hmark hn _ ih =>
    refine .func (h.cell _ _ hc (.inl hmark)) hmark hn fun j v x hj hx => ih j v x hj hx fun p e => ?_
    obtain ⟨e', he, hm⟩ := hi.1 _ _ hc v (Array.mem_iff_getElem?.mpr ⟨j, hj⟩) p e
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

/-- **When task `b` goes on after `a`, what `a` holds is safe from `b` too.** `b` holds what it held when it paused. -/
theorem turn {a b : State} (hs : Safe a b.Holds) (ht : There a) (hi : Inside a) :
    Safe { b with cells := a.cells, rows := a.rows } a.Holds := by
  intro u p hu hp
  have hlt : p < a.cells.size := by
    rcases hu with hu | ⟨w, hw, hu⟩
    · exact ht.1 _ hu p hp
    · exact ht.2.1 w hw _ hu p hp
  refine ⟨a.cells[p], Array.getElem?_eq_getElem hlt, ?_⟩
  cases hm : a.cells[p].marked with
  | true => exact .inl rfl
  | false =>
    have none : ∀ v, b.Holds v → v.list? ≠ some p := fun v hb e => by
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
      fun q c hc v hv => bare v (hi.1 q c hc v hv), fun row hr v hv => bare v (hi.2 row hr v hv)⟩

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
