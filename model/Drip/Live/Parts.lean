import Drip.Live.Good

/-! Tasks inside a task.

`Nest` holds between any two steps: a part that waits has all tasks around it there, they wait for their parts, and they are in
the same scopes and version. So nobody goes on while one of its parts is left. -/

namespace Drip.Live

variable {k : Control} {t t' : Task}

/-- Those of `tasks` that stand around `t` wait for their parts, and see what it sees. -/
def Around (tasks : List Task) (t : Task) : Prop := ∀ x ∈ tasks, x.id ∈ t.outers →
  x.wait = .parts ∧ x.ver = t.ver ∧ x.scopes = t.scopes ∧ ∃ pre, t.outers = pre ++ x.id :: x.outers

def AllThere (tasks : List Task) (t : Task) : Prop := ∀ o ∈ t.outers, ∃ x ∈ tasks, x.id = o

structure Nested (tasks : List Task) (next : Nat) : Prop where
  around : ∀ t ∈ tasks, Around tasks t
  there : ∀ t ∈ tasks, AllThere tasks t
  old : ∀ t ∈ tasks, ∀ o ∈ t.outers, o < next

/-- For the running task. Closing a scope may have stopped its event around it, but then all of it. -/
structure Runs (tasks : List Task) (next : Nat) (t : Task) : Prop where
  around : Around tasks t
  whole : AllThere tasks t ∨ ∀ x ∈ tasks, x.root ≠ t.root
  old : ∀ o ∈ t.outers, o < next

structure Nest (k : Control) : Prop where
  waits : Nested k.tasks k.next
  runs : ∀ t, k.running = some t → Runs k.tasks k.next t

/-! ## One event -/

theorem root_of (h : t.outers = pre ++ x.id :: x.outers) : t.root = Task.root x := by
  unfold Task.root
  rw [h, List.getLast?_append, List.getLast?_cons]
  cases x.outers.getLast? <;> rfl

theorem Around.root (h : Around tasks t) (hx : x ∈ tasks) (hi : x.id ∈ t.outers) : t.root = x.root := by
  obtain ⟨_, _, _, _, he⟩ := h x hx hi
  exact root_of he

theorem Around.trans (h : Around tasks t) (hx : x ∈ tasks) (hi : x.id ∈ t.outers) (ho : o ∈ x.outers) : o ∈ t.outers := by
  obtain ⟨_, _, _, pre, he⟩ := h x hx hi
  rw [he]
  simp [ho]

/-- It keeps its place. -/
def Placed (a b : Task) : Prop := a.id = b.id ∧ a.outers = b.outers ∧ a.ver = b.ver ∧ a.scopes = b.scopes

theorem Placed.rfl : Placed t t := ⟨Eq.refl _, Eq.refl _, Eq.refl _, Eq.refl _⟩

theorem Placed.trans (h : Placed a b) (h' : Placed b c) : Placed a c :=
  ⟨h.1.trans h'.1, h.2.1.trans h'.2.1, h.2.2.1.trans h'.2.2.1, h.2.2.2.trans h'.2.2.2⟩

theorem Placed.root (h : Placed a b) : a.root = b.root := by unfold Task.root; rw [h.1, h.2.1]

theorem Around.placed (h : Around tasks a) (hp : Placed a b) : Around tasks b := by
  intro x hx hi
  rw [← hp.2.1, ← hp.2.2.1, ← hp.2.2.2]
  exact h x hx (hp.2.1 ▸ hi)

theorem Runs.placed (h : Runs tasks next a) (hp : Placed a b) : Runs tasks next b :=
  ⟨h.around.placed hp, h.whole.imp (fun h o ho => h o (hp.2.1 ▸ ho)) (fun h x hx => hp.root ▸ h x hx), fun o ho => h.old o (hp.2.1 ▸ ho)⟩

theorem Nested.mono (h : Nested tasks n) (hn : n ≤ n') : Nested tasks n' :=
  ⟨h.around, h.there, fun t ht o ho => Nat.lt_of_lt_of_le (h.old t ht o ho) hn⟩

theorem Runs.mono (h : Runs tasks n t) (hn : n ≤ n') : Runs tasks n' t :=
  ⟨h.around, h.whole, fun o ho => Nat.lt_of_lt_of_le (h.old o ho) hn⟩

theorem Nested.same (h : Nested a n) (hm : ∀ x, x ∈ a ↔ x ∈ b) : Nested b n :=
  ⟨fun t ht x hx => h.around t ((hm t).mpr ht) x ((hm x).mpr hx),
    fun t ht o ho => by obtain ⟨x, hx, he⟩ := h.there t ((hm t).mpr ht) o ho; exact ⟨x, (hm x).mp hx, he⟩,
    fun t ht => h.old t ((hm t).mpr ht)⟩

/-! ## Fewer tasks -/

theorem Around.less (h : Around tasks t) (q : Task → Bool) {f : Task → Task} (hf : ∀ x, Placed x (f x))
    (hw : ∀ x ∈ tasks, q x = true → x.id ∈ t.outers → x.wait = .parts → (f x).wait = .parts) :
    Around ((tasks.filter q).map f) t := by
  intro x hx hi
  obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
  have hy := List.mem_filter.mp hy
  obtain ⟨h1, h2, h3, h4⟩ := hf y
  rw [← h1] at hi ⊢
  rw [← h2, ← h3, ← h4]
  have := h y hy.1 hi
  exact ⟨hw y hy.1 hy.2 hi this.1, this.2⟩

/-- When a task goes, its parts have to go too. -/
theorem Nested.less (h : Nested tasks n) (q : Task → Bool) {f : Task → Task} (hf : ∀ x, Placed x (f x))
    (hq : ∀ x ∈ tasks, q x = true → ∀ y ∈ tasks, y.id ∈ x.outers → q y = true)
    (hw : ∀ x ∈ tasks, q x = true → ∀ y ∈ tasks, y.id ∈ x.outers → y.wait = .parts → (f y).wait = .parts) :
    Nested ((tasks.filter q).map f) n := by
  refine ⟨?_, ?_, ?_⟩
  · intro t ht
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
    have hx := List.mem_filter.mp hx
    exact ((h.around x hx.1).less q hf fun y hy _ hi => hw x hx.1 hx.2 y hy hi).placed (hf x)
  · intro t ht o ho
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
    have hx := List.mem_filter.mp hx
    rw [← (hf x).2.1] at ho
    obtain ⟨y, hy, rfl⟩ := h.there x hx.1 o ho
    exact ⟨f y, List.mem_map_of_mem (List.mem_filter.mpr ⟨hy, hq x hx.1 hx.2 y hy ho⟩), (hf y).1.symm⟩
  · intro t ht o ho
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
    exact h.old x (List.mem_filter.mp hx).1 o ((hf x).2.1 ▸ ho)

theorem free_placed (over : List Nat) (a : Answer) (t : Task) : Placed t (t.free over a) := by
  unfold Task.free
  split
  · split <;> exact .rfl
  · split <;> exact .rfl
  · exact .rfl

theorem free_parts (over : List Nat) (a : Answer) (h : t.wait = .parts) : (t.free over a).wait = .parts := by
  unfold Task.free
  simp [h]

theorem hears_placed (o place : Nat) (left : Bool) (a : Answer) (t : Task) : Placed t (t.hears o place left a) := by
  unfold Task.hears
  split
  · split <;> exact .rfl
  · exact .rfl

/-- Stopping takes whole events. -/
theorem whole_root (k : Control) (which : Task → Bool) (h : a.root = b.root) : k.whole which a = k.whole which b := by
  unfold Control.whole; rw [h]

theorem stop_nested (h : Nested k.tasks n) (which : Task → Bool) : Nested (k.stop which).control.tasks n := by
  refine h.less (!k.whole which ·) (free_placed _ _) ?_ fun _ _ _ _ _ _ => free_parts _ _
  intro x hx hq y hy hi
  rwa [← whole_root k which ((h.around x hx).root hy hi)]

theorem stop_runs (h : Runs k.tasks n t) (which : Task → Bool) : Runs (k.stop which).control.tasks n t := by
  refine ⟨h.around.less (!k.whole which ·) (free_placed _ _) fun _ _ _ _ => free_parts _ _, ?_, h.old⟩
  have fewer : ∀ x ∈ (k.stop which).control.tasks, ∃ y ∈ k.tasks, k.whole which y = false ∧ y.root = x.root := by
    intro x hx
    obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
    have hy := List.mem_filter.mp hy
    exact ⟨y, hy.1, by simpa using hy.2, (free_placed _ _ y).root⟩
  cases hs : k.whole which t with
  | true =>
    refine .inr fun x hx he => ?_
    obtain ⟨y, _, hw, hr⟩ := fewer x hx
    rw [whole_root k which (hr.trans he), hs] at hw
    cases hw
  | false =>
    refine h.whole.imp (fun hall o ho => ?_) fun hno x hx he => ?_
    · obtain ⟨y, hy, rfl⟩ := hall o ho
      refine ⟨_, List.mem_map_of_mem (List.mem_filter.mpr ⟨hy, ?_⟩), (free_placed _ _ y).1.symm⟩
      rw [← whole_root k which (h.around.root hy ho), hs]
      rfl
    · obtain ⟨y, hy, _, hr⟩ := fewer x hx
      exact hno y hy (hr.trans he)

/-! ## One more task -/

theorem Nested.add (h : Nested tasks n) (ha : Around tasks t) (hall : AllThere tasks t) (ho : ∀ o ∈ t.outers, o < n)
    (self : t.id ∉ t.outers) (free : ∀ x ∈ tasks, t.id ∉ x.outers) : Nested (tasks ++ [t]) n := by
  refine ⟨?_, ?_, ?_⟩
  · intro x hx y hy hi
    rcases List.mem_append.mp hx with hx | hx <;> rcases List.mem_append.mp hy with hy | hy
    · exact h.around x hx y hy hi
    · rw [List.mem_singleton.mp hy] at hi
      exact absurd hi (free x hx)
    · rw [List.mem_singleton.mp hx] at hi ⊢
      exact ha y hy hi
    · rw [List.mem_singleton.mp hx, List.mem_singleton.mp hy] at hi
      exact absurd hi self
  · intro x hx o hi
    rcases List.mem_append.mp hx with hx | hx
    · obtain ⟨y, hy, he⟩ := h.there x hx o hi
      exact ⟨y, List.mem_append.mpr (.inl hy), he⟩
    · simp only [List.mem_singleton] at hx
      obtain ⟨y, hy, he⟩ := hall o (hx ▸ hi)
      exact ⟨y, List.mem_append.mpr (.inl hy), he⟩
  · intro x hx o hi
    rcases List.mem_append.mp hx with hx | hx
    · exact h.old x hx o hi
    · simp only [List.mem_singleton] at hx
      exact ho o (hx ▸ hi)

/-- A new event, or a run of a `single fn` -/
theorem Nested.event (h : Nested tasks n) (hi : t.id = n) (ho : t.outers = []) : Nested (tasks ++ [t]) (n + 1) := by
  refine (h.mono (Nat.le_succ _)).add ?_ ?_ ?_ ?_ ?_
  · intro x _ hi; rw [ho] at hi; cases hi
  · intro o hi; rw [ho] at hi; cases hi
  · intro o hi; rw [ho] at hi; cases hi
  · intro hi; rw [ho] at hi; cases hi
  · exact fun x hx hi' => Nat.lt_irrefl _ (hi ▸ h.old x hx _ hi')

/-- The parts of a task that already waits for them -/
theorem Nested.split (h : Nested tasks n) (ht : t ∈ tasks) (hw : t.wait = .parts) (hid : t.id < n) (self : t.id ∉ t.outers)
    (one : ∀ x ∈ tasks, x.id = t.id → x = t)
    (hs : t'.id = t.id ∧ t'.outers = t.outers ∧ t'.ver = t.ver ∧ t'.scopes = t.scopes)
    (parts : List (Nat × Val)) (place : Nat) : Nested (tasks ++ t'.split n place parts) (n + parts.length) := by
  induction parts generalizing tasks n place with
  | nil => simpa [Task.split] using h
  | cons x rest ih =>
    obtain ⟨h1, h2, h3, h4⟩ := hs
    have old := h.old t ht
    let new : Task :=
      { id := n, job := .part place, scopes := t'.scopes, ver := t'.ver, fn := x.1, regs := newRegs x.2
        wait := .got (.ok x.2), outers := t'.id :: t'.outers }
    have hadd : Nested (tasks ++ [new]) (n + 1) := by
      refine (h.mono (Nat.le_succ n)).add ?_ ?_ ?_ ?_ ?_
      · intro y hy hi
        simp only [new, h1, h2, h3, h4, List.mem_cons] at hi ⊢
        by_cases hi' : y.id ∈ t.outers
        · obtain ⟨a, b, c, pre, he⟩ := h.around t ht y hy hi'
          exact ⟨a, b, c, t.id :: pre, by simp [he]⟩
        · -- It's the task itself, or another one with its number.
          have := one y hy (hi.resolve_right hi')
          subst this
          exact ⟨hw, rfl, rfl, [], rfl⟩
      · intro o ho
        simp only [new, h1, h2, List.mem_cons] at ho
        rcases ho with rfl | ho
        · exact ⟨t, ht, rfl⟩
        · exact h.there t ht o ho
      · intro o ho
        simp only [new, h1, h2, List.mem_cons] at ho
        rcases ho with rfl | ho
        · exact Nat.lt_succ_of_lt hid
        · exact Nat.lt_succ_of_lt (old o ho)
      · intro ho
        simp only [new, h1, h2, List.mem_cons] at ho
        rcases ho with ho | ho
        · exact absurd ho (Nat.ne_of_gt hid)
        · exact Nat.lt_irrefl _ (old n ho)
      · intro y hy hi
        exact Nat.lt_irrefl _ (h.old y hy n hi)
    have := ih hadd (List.mem_append.mpr (.inl ht)) (Nat.lt_succ_of_lt hid) (fun y hy he => by
      rcases List.mem_append.mp hy with hy | hy
      · exact one y hy he
      · simp only [List.mem_singleton] at hy
        subst hy
        exact absurd he (Nat.ne_of_gt hid)) (place + 1)
    simp only [List.append_assoc, List.cons_append, List.nil_append] at this
    simp only [Task.split, List.length_cons, Nat.add_comm rest.length 1, ← Nat.add_assoc]
    exact this

/-! ## The steps of a task -/

theorem ids (h : TasksGood k.next k.code (t :: k.tasks)) : ∀ x ∈ k.tasks, x.id ≠ t.id :=
  fun x hx he => (List.pairwise_cons.mp h.apart).1 x hx |>.1 he.symm

/-- Nobody has the running task around it. -/
theorem no_parts (h : TasksGood k.next k.code (t :: k.tasks)) (hn : Nested k.tasks n) : ∀ x ∈ k.tasks, t.id ∉ x.outers := by
  intro x hx hi
  obtain ⟨y, hy, he⟩ := hn.there x hx _ hi
  exact ids h y hy he

theorem outer_some (h : k.outer t = some o) : o ∈ k.tasks ∧ o.id ∈ t.outers := by
  unfold Control.outer at h
  cases hh : t.outers.head? with
  | none => simp [hh] at h
  | some i =>
    simp only [hh, Option.bind_some] at h
    have he := List.find?_some h
    simp only [decide_eq_true_eq] at he
    exact ⟨List.mem_of_find?_eq_some h, he ▸ List.mem_of_mem_head? hh⟩

theorem isIn_iff {t : Task} : t.isIn o = true ↔ o ∈ t.outers := by simp [Task.isIn]

theorem hears_other {x : Task} (h : x.id ≠ o) (place : Nat) (left : Bool) (a : Answer) : x.hears o place left a = x := by
  unfold Task.hears; rw [ite_eq_right h]

theorem over_nested (h : Nested k.tasks n) (t : Task) (a : Answer) (ops : List Op) (out : Out) :
    Nested (k.over t a ops out).control.tasks n := by
  unfold Control.over
  split
  · next o _ =>
    refine h.less _ (hears_placed _ _ _ _) ?_ ?_
    · intro x hx hq y hy hi
      cases hg : a.good with
      | true => rfl
      | false =>
        simp only [hg, Bool.false_or, Bool.not_eq_eq_eq_not, Bool.not_true] at hq ⊢
        cases hin : y.isIn o.id with
        | false => rfl
        | true => rw [isIn_iff.mpr ((h.around x hx).trans hy hi (isIn_iff.mp hin))] at hq; cases hq
    · intro x hx hq y hy hi hw
      by_cases he : y.id = o.id
      · have hin : x.isIn o.id = true := isIn_iff.mpr (he ▸ hi)
        have left : k.tasks.any (·.isIn o.id) = true := List.any_eq_true.mpr ⟨x, hx, hin⟩
        cases a with
        | ok v => simp [Task.hears, he, left, hw]
        | _ => simp [Answer.good, hin] at hq
      · rw [hears_other he]; exact hw
  · have := h.less (fun _ => true) (free_placed [t.id] a.outside) (fun _ _ _ _ _ _ => rfl)
      fun _ _ _ _ _ _ => free_parts _ _
    rwa [List.filter_eq_self.mpr fun _ _ => rfl] at this

theorem stopped_nested (h : Nested k.tasks n) (t : Task) : Nested (endStopped k t).control.tasks n := by
  have h1 := stop_nested (k := { k with running := none }) h (·.root = t.root)
  have := h1.less (fun _ => true) (free_placed [t.id] .bug) (fun _ _ _ _ _ _ => rfl) fun _ _ _ _ _ _ => free_parts _ _
  rwa [List.filter_eq_self.mpr fun _ _ => rfl] at this

theorem canWait_there (h : k.canWait t = true) : AllThere k.tasks t := by
  simp only [Control.canWait, Bool.and_eq_true] at h
  intro o ho
  obtain ⟨x, hx, he⟩ := List.any_eq_true.mp (List.all_eq_true.mp h.2 o ho)
  exact ⟨x, hx, by simpa using he⟩

theorem not_self (h : ∀ x ∈ tasks, x.id ≠ t.id) (hall : AllThere tasks t) : t.id ∉ t.outers := fun hi => by
  obtain ⟨x, hx, he⟩ := hall _ hi
  exact h x hx he

theorem over_running (k : Control) (t : Task) (a : Answer) (ops : List Op) (out : Out) :
    (k.over t a ops out).control.running = none ∧ (k.over t a ops out).control.next = k.next := by
  unfold Control.over; split <;> exact ⟨rfl, rfl⟩

theorem over_nest (h : Nested k.tasks k.next) (t : Task) (a : Answer) (ops : List Op) (out : Out) :
    Nest (k.over t a ops out).control := by
  have hr := over_running k t a ops out
  exact ⟨hr.2 ▸ over_nested h t a ops out, fun x hx => by rw [hr.1] at hx; cases hx⟩

theorem stopped_nest (h : Nested k.tasks k.next) (t : Task) : Nest (endStopped k t).control :=
  ⟨stopped_nested h t, fun x hx => by cases hx⟩

theorem pause_nest (h : Nested k.tasks k.next) (hr : Runs k.tasks k.next t) (hid : ∀ x ∈ k.tasks, x.id ≠ t.id)
    (hp : Placed t t') (outs : List Out) : Nest (pause k t' outs).control := by
  replace hr := hr.placed hp
  rw [hp.1] at hid
  unfold pause
  split
  · next hw =>
    have hall := canWait_there hw
    refine ⟨?_, fun x hx => by cases hx⟩
    refine h.add (t := { t' with part := t'.part + 1 }) (hr.around.placed .rfl) hall hr.old (not_self hid hall) ?_
    intro x hx hi
    obtain ⟨y, hy, he⟩ := h.there x hx _ hi
    exact hid y hy he
  · exact stopped_nest h _

theorem go_nest (h : Nested k.tasks k.next) (hr : Runs k.tasks k.next t) (hp : Placed t t') : Nest (k.with t') :=
  ⟨h, fun x hx => by cases hx; exact hr.placed hp⟩

theorem shut_nested (h : Nested k.tasks n) (which : Scope → Bool) : Nested (k.shut which).control.tasks n :=
  stop_nested (k := k.closing which) h _

theorem shut_runs (h : Runs k.tasks n t) (which : Scope → Bool) : Runs (k.shut which).control.tasks n t :=
  stop_runs (k := k.closing which) h _

theorem open_nested (h : Nested k.tasks k.next) (hr : Runs k.tasks k.next t) (chain : List Nat) (kind key : Nat) :
    let k' := (k.openScope chain kind key).control
    Nested k'.tasks k'.next ∧ Runs k'.tasks k'.next t := by
  unfold Control.openScope
  split
  · exact ⟨h, hr⟩
  · split
    · exact ⟨h, hr⟩
    · exact ⟨(shut_nested h _).mono (Nat.le_succ _), (shut_runs hr _).mono (Nat.le_succ _)⟩

theorem exec_nest (hg : Good (k.with t)) (h : Nested k.tasks k.next) (hr : Runs k.tasks k.next t) (m : Mem) (i : Ins) :
    Nest (exec k m t i).control := by
  have go {t' : Task} (hp : Placed t t') : Nest (k.with t') := go_nest h hr hp
  have over (a : Answer) (ops : List Op) (out : Out) := over_nest h t a ops out
  have hid := ids hg.tasks
  cases i with
  | num => exact go .rfl
  | add => simp only [exec]; split <;> first | exact go .rfl | exact over _ _ _
  | read => simp only [exec]; split <;> first | exact go .rfl | exact over _ _ _
  | peek => simp only [exec]; split <;> exact go .rfl
  | write => simp only [exec]; split <;> first | exact go .rfl | exact over _ _ _
  | more => simp only [exec]; (repeat' split) <;> first | exact go .rfl | exact over _ _ _
  | make => exact go .rfl
  | get => simp only [exec]; split <;> first | exact go .rfl | exact over _ _ _
  | set => simp only [exec]; split <;> first | exact go .rfl | exact over _ _ _
  | call =>
    refine pause_nest (k := { k with next := k.next + 1 }) (h.mono (Nat.le_succ _)) (hr.mono (Nat.le_succ _)) hid ?_ _
    exact .rfl
  | single r name up a undo =>
    simp only [exec]
    split
    · split <;> refine pause_nest h hr hid ?_ _ <;> exact .rfl
    · split
      · exact over _ _ _
      · refine pause_nest (k := { k with next := k.next + 1, tasks := k.tasks ++ [_] }) (t := t) ?_ ?_ ?_ ?_ _
        · exact h.event rfl rfl
        · have old := hr.mono (Nat.le_succ k.next)
          have hne : k.next ∉ t.outers := fun hi => Nat.lt_irrefl _ (hr.old _ hi)
          refine ⟨?_, ?_, old.old⟩
          · intro x hx hi
            rcases List.mem_append.mp hx with hx | hx
            · exact hr.around x hx hi
            · rw [List.mem_singleton.mp hx] at hi
              exact absurd hi hne
          · refine hr.whole.imp (fun hall o ho => ?_) fun hno x hx => ?_
            · obtain ⟨y, hy, he⟩ := hall o ho
              exact ⟨y, List.mem_append.mpr (.inl hy), he⟩
            · rcases List.mem_append.mp hx with hx | hx
              · exact hno x hx
              · rw [List.mem_singleton.mp hx]
                -- The number of the new one is new.
                intro (he : k.next = t.root)
                have hl : t.root < k.next := by
                  unfold Task.root
                  cases hl : t.outers.getLast? with
                  | none => exact (hg.tasks.known t (by simp [Control.all])).1
                  | some o => exact hr.old o (List.mem_of_getLast? hl)
                exact Nat.ne_of_lt hl he.symm
        · intro x hx
          rcases List.mem_append.mp hx with hx | hx
          · exact hid x hx
          · rw [List.mem_singleton.mp hx]
            exact Nat.ne_of_gt (hg.tasks.known t (by simp [Control.all])).1
        · exact .rfl
  | together r parts undo =>
    simp only [exec]
    split
    · exact over _ _ _
    · split
      · exact stopped_nest h t
      · next hw =>
        have hw : k.canWait t = true := by simpa using hw
        have known := (hg.tasks.known t (by simp [Control.all])).1
        have hall := canWait_there hw
        let t' : Task := { t with place := t.place + 1, wait := .parts, into := r, undo := undo, part := t.part + 1 }
        have h1 : Nested (k.tasks ++ [t']) k.next :=
          h.add (hr.around.placed .rfl) hall hr.old (not_self hid hall) (no_parts (t := t) hg.tasks h)
        have h2 := h1.split (t := t') (t' := t) (by simp) rfl known (not_self hid hall) (by
          intro x hx he
          rcases List.mem_append.mp hx with hx | hx
          · exact absurd he (hid x hx)
          · exact List.mem_singleton.mp hx) ⟨rfl, rfl, rfl, rfl⟩ (parts.map fun x => (x.1, t.regs.getD x.2 (.num 0))) 0
        simp only [List.length_map] at h2
        unfold pause
        rw [ite_eq_left]
        · refine ⟨h2.same fun x => ?_, fun x hx => by cases hx⟩
          simp only [List.mem_append, t']
          grind
        · simp only [Control.canWait, Bool.and_eq_true] at hw ⊢
          refine ⟨hw.1, List.all_eq_true.mpr fun o ho => ?_⟩
          have := List.all_eq_true.mp hw.2 o ho
          rw [List.any_append, this]
          rfl
  | enter up kind key =>
    simp only [exec]
    split
    · exact stopped_nest h t
    · split
      · exact over_nest (k := { k with next := k.next + 1 }) (h.mono (Nat.le_succ _)) t ..
      · have := open_nested h hr (t.scopes.drop up) kind key
        exact go_nest this.1 this.2 .rfl
  | exit up kind => exact go_nest (k := (k.shut _).control) (shut_nested h _) (shut_runs hr _) .rfl
  | forget up kind key =>
    simp only [exec]
    split
    · exact stopped_nest h t
    · exact go_nest (k := (k.shut _).control) (shut_nested h _) (shut_runs hr _) .rfl
  | undo => exact go .rfl
  | tell what a => exact go .rfl
  | quit =>
    simp only [exec]
    split
    · exact over_nest h ..
    · exact stopped_nest h t
  | done => exact over _ _ _
  | fail => exact over _ _ _
  | bug => exact over _ _ _

/-! ## Every step -/

theorem tidy_nest {p : Plan} (h : Nest p.control) : Nest p.tidy.control := by
  unfold Plan.tidy
  split
  · exact h
  · exact ⟨h.waits, h.runs⟩

/-- A task that waits for something else than its parts has none, so it can be taken out. -/
theorem taken_nest (h : Nested k.tasks n) (ht : t ∈ k.tasks) (hw : t.wait ≠ .parts) :
    Nested (k.tasks.filter (·.id ≠ t.id)) n ∧ Runs (k.tasks.filter (·.id ≠ t.id)) n t := by
  have none : ∀ x ∈ k.tasks, t.id ∉ x.outers := fun x hx hi => hw (h.around x hx t ht hi).1
  constructor
  · have := h.less (fun x => x.id ≠ t.id) (f := id) (fun _ => .rfl)
      (fun x hx _ y _ hi => decide_eq_true fun he => none x hx (he ▸ hi)) fun _ _ _ _ _ _ h => h
    rwa [List.map_id] at this
  · refine ⟨fun x hx => h.around t ht x (List.mem_filter.mp hx).1, .inl fun o ho => ?_, h.old t ht⟩
    obtain ⟨x, hx, he⟩ := h.there t ht o ho
    exact ⟨x, List.mem_filter.mpr ⟨hx, decide_eq_true fun hx => none t ht (hx ▸ he ▸ ho)⟩, he⟩

theorem resume_nest (h : Nested k.tasks k.next) (hr : Runs k.tasks k.next t) (a : Answer) : Nest (resume k t a).control := by
  cases a with
  | ok v => exact go_nest h hr .rfl
  | failed =>
    simp only [resume]
    split
    · exact over_nest h ..
    · exact go_nest h hr .rfl
  | undone => exact over_nest h ..
  | bug => exact over_nest h ..

theorem start_nest (h : Nest k) (scope fn : Nat) (job : Job) (input : Val) : Nest (k.start scope fn job input).control := by
  unfold Control.start
  split
  · split
    · refine ⟨h.waits.mono (Nat.le_succ _), fun t ht => ?_⟩
      cases ht
      exact ⟨fun x _ hi => (by cases hi), .inl (fun o ho => (by cases ho)), fun o ho => (by cases ho)⟩
    · exact h
  · exact h

theorem outside_nest (h : Nest k) (hr : k.running = none) (s : Step) : Nest (k.outside s).control := by
  have goes {t : Task} (ht : t ∈ k.tasks) (hw : t.wait ≠ .parts) (a : Answer) :
      Nest (resume { k with tasks := k.tasks.filter (·.id ≠ t.id) } t a).tidy.control :=
    have := taken_nest h.waits ht hw
    tidy_nest (resume_nest this.1 this.2 a)
  have stops (which : Task → Bool) : Nest (k.stop which).control :=
    ⟨stop_nested h.waits which, fun x hx => absurd (hr.symm.trans hx) (by simp)⟩
  cases s with
  | event => exact start_nest h ..
  | wake id =>
    simp only [Control.outside]
    split
    · next hf => split
                 · next hw => exact goes (List.mem_of_find?_eq_some hf) (by simp [hw]) _
                 · exact h
    · exact h
  | answer call a =>
    simp only [Control.outside]
    split
    · next hf =>
      have hw := List.find?_some hf
      simp only [decide_eq_true_eq] at hw
      exact goes (List.mem_of_find?_eq_some hf) (by simp [hw]) _
    · exact h
  | refresh scope name =>
    simp only [Control.outside]
    split
    · split
      · exact h
      · exact tidy_nest (start_nest (stops _) ..)
    · exact start_nest h ..
  | leave scope name =>
    have he := leave_ops k scope name
    have hs := stops fun t => t.fetches scope name && !k.waited t
    refine tidy_nest ⟨he.2.1 ▸ hs.waits.mono he.2.2.2, fun x hx => ?_⟩
    rw [he.2.2.1, hr] at hx
    cases hx
  | entry scope kind key shown =>
    have he := entry_tasks k scope kind key shown
    refine ⟨?_, fun x hx => ?_⟩
    · show Nested (k.entry ..).control.tasks (k.entry ..).control.next
      exact he.1 ▸ h.waits.mono he.2.2.2.1
    · rw [show (k.outside (.entry scope kind key shown)).control.running = k.running from he.2.1, hr] at hx
      cases hx
  | on scope fn =>
    simp only [Control.outside]
    split
    · exact start_nest h ..
    · exact h
  | forget kept held => exact tidy_nest ⟨shut_nested h.waits _, fun x hx => absurd (hr.symm.trans hx) (by simp)⟩
  | load new now =>
    simp only [Control.outside]
    apply tidy_nest
    unfold Control.load
    simp only
    split
    · exact h
    · have := stops (k.inWay new)
      exact ⟨this.waits.mono (Nat.le_succ _), fun x hx => (this.runs x hx).mono (Nat.le_succ _)⟩
  | go => exact h
  | move => exact h
  | cut => exact h
  | cancel => exact h
  | put => exact h
  | fetch => exact h

theorem own_nest (h : Nest k) (hr : k.running = none) (s : Step) (hs : k.own s = some p) : Nest p.control := by
  cases s with
  | cancel => cases hs; exact tidy_nest ⟨stop_nested h.waits _, fun x hx => absurd (hr.symm.trans hx) (by simp)⟩
  | put => cases hs; exact h
  | fetch =>
    cases hs
    split
    · exact h
    · exact start_nest h ..
  | _ => cases hs

theorem act_nest (hg : Good k) (h : Nest k) (m : Mem) (s : Step) : Nest (act k m s).control := by
  unfold act
  split
  · next t hr =>
    split
    · split
      · have hk : ({ k with running := none } : Control).with t = k := by cases k; cases hr; rfl
        exact tidy_nest (exec_nest (k := { k with running := none }) (hk ▸ hg) h.waits (h.runs t hr) m _)
      · exact h
    · exact h
  · next hr =>
    split
    · next ho => exact own_nest h hr s ho
    split
    · split
      · next scope fn _ _ => exact start_nest (k := { k with due := k.due.erase (scope, fn) }) ⟨h.waits, h.runs⟩ ..
      · exact h
    · exact outside_nest h hr s

theorem plan_nest (hg : Good k) (h : Nest k) (m : Mem) (s : Step) : Nest (plan k m s).control :=
  have ha := act_nest hg h m s
  ⟨ha.waits, ha.runs⟩

theorem move_placed (p : Nat → Nat) (t : Task) : Placed t (t.move p) := .rfl

theorem move_nest (h : Nest k) (p : Nat → Nat) : Nest (k.move p) := by
  have parts (x : Task) (hx : x.wait = .parts) : (x.move p).wait = .parts := by simp [Task.move, hx, Wait.move]
  constructor
  · have := h.waits.less (fun _ => true) (move_placed p) (fun _ _ _ _ _ _ => rfl) fun _ _ _ y _ _ hw => parts y hw
    rwa [List.filter_eq_self.mpr fun _ _ => rfl] at this
  · intro t ht
    cases hr : k.running with
    | none => simp [Control.move, hr] at ht
    | some x =>
      simp only [Control.move, hr, Option.map_some, Option.some.injEq] at ht
      subst ht
      have hx := h.runs x hr
      refine Runs.placed (a := x) ⟨?_, ?_, hx.old⟩ (move_placed p x)
      · have := hx.around.less (fun _ => true) (move_placed p) fun y _ _ _ hw => parts y hw
        rwa [List.filter_eq_self.mpr fun _ _ => rfl] at this
      · refine hx.whole.imp (fun hall o ho => ?_) fun hno y hy => ?_
        · obtain ⟨y, hy, he⟩ := hall o ho
          exact ⟨_, List.mem_map_of_mem hy, he⟩
        · obtain ⟨z, hz, rfl⟩ := List.mem_map.mp hy
          exact hno z hz

theorem step_nest {e : Engine} (hg : Good e.control) (h : Nest e.control) (s : Step) : Nest (e.step s).1.control := by
  cases s with
  | move i j =>
    simp only [Engine.step]
    split
    · exact move_nest h _
    · exact h
  | cut n => simp only [Engine.step]; split <;> exact h
  | _ => exact plan_nest hg h e.mem _

theorem begin_nest (m : Module) : Nest (Engine.begin m).control := by
  refine ⟨⟨?_, ?_, ?_⟩, ?_⟩ <;> simp [Engine.begin]

theorem run_nest {e : Engine} (hg : Good e.control) (ht : Tidy e.control) (h : Nest e.control) (steps : List Step) :
    Nest (e.run steps).control := by
  induction steps generalizing e with
  | nil => exact h
  | cons s rest ih =>
    have hs := step_good hg ht s
    exact ih hs.1.1 hs.2 (step_nest hg h s)

end Drip.Live
