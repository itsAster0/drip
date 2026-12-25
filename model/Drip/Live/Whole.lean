import Drip.Live.Proof

/-! `else undo` takes back a whole event, with everything that its parts changed.

`Owned` says who can still take back a write: a task that is there and belongs to the event that made it. Only when the
event is over, or stopped, are its writes final. -/

namespace Drip.Live

variable {k k' : Control} {t t' : Task} {log log' : Log}

structure Owned (k : Control) (log : Log) : Prop where
  theirs : ∀ w ∈ log, ∀ x p, w.owner = some (x, p) → ∃ t ∈ k.all, t.id = x ∧ some t.root = w.event
  final : ∀ w ∈ log, w.owner = none → ∀ t ∈ k.all, AllThere k.tasks t → some t.root ≠ w.event
  old : ∀ w ∈ log, ∀ ev, w.event = some ev → ev < k.next

/-- Every event that goes on was there before, or is new. -/
structure Later (k k' : Control) : Prop where
  next : k.next ≤ k'.next
  tasks : ∀ t' ∈ k'.all, AllThere k'.tasks t' → (∃ t ∈ k.all, AllThere k.tasks t ∧ t.root = t'.root) ∨ k.next ≤ t'.root

/-- What a step may do to a write: nothing, give it to another task of the event, or make it final when the event is over. -/
theorem Owned.change (h : Owned k log) (l : Later k k') (hw : ∀ w ∈ log', ∃ w₀ ∈ log, w.event = w₀.event ∧
    ((w.owner = w₀.owner ∧ ∀ x p, w₀.owner = some (x, p) → ∃ t ∈ k'.all, t.id = x ∧ some t.root = w₀.event) ∨
     (∃ t ∈ k'.all, ∃ p, w.owner = some (t.id, p) ∧ some t.root = w₀.event) ∨
     (w.owner = none ∧ ∀ t ∈ k'.all, AllThere k'.tasks t → some t.root ≠ w₀.event))) : Owned k' log' := by
  refine ⟨?_, ?_, ?_⟩
  · intro w hin x p ho
    obtain ⟨w₀, h₀, he, hc⟩ := hw w hin
    rw [he]
    rcases hc with ⟨hs, ht⟩ | ⟨t, ht, q, hs, hr⟩ | ⟨hs, _⟩
    · exact ht x p (hs ▸ ho)
    · rw [hs] at ho
      cases ho
      exact ⟨t, ht, rfl, hr⟩
    · rw [hs] at ho; cases ho
  · intro w hin ho t ht hall
    obtain ⟨w₀, h₀, he, hc⟩ := hw w hin
    rw [he]
    rcases hc with ⟨hs, _⟩ | ⟨_, _, q, hs, _⟩ | ⟨_, hf⟩
    · rcases l.tasks t ht hall with ⟨x, hx, hxa, hr⟩ | hr
      · exact hr ▸ h.final w₀ h₀ (hs ▸ ho) x hx hxa
      · exact fun he => absurd (h.old w₀ h₀ _ he.symm) (Nat.not_lt_of_le hr)
    · rw [hs] at ho; cases ho
    · exact hf t ht hall
  · intro w hin ev hev
    obtain ⟨w₀, h₀, he, _⟩ := hw w hin
    exact Nat.lt_of_lt_of_le (h.old w₀ h₀ ev (he ▸ hev)) l.next

/-- Nothing happens to the writes. -/
theorem Owned.keep (h : Owned k log) (l : Later k k')
    (stay : ∀ t ∈ k.all, ∃ t' ∈ k'.all, t'.id = t.id ∧ t'.root = t.root) : Owned k' log :=
  h.change l fun w hw => ⟨w, hw, rfl, .inl ⟨rfl, fun x p ho => by
    obtain ⟨t, ht, hi, hr⟩ := h.theirs w hw x p ho
    obtain ⟨t', ht', hi', hr'⟩ := stay t ht
    exact ⟨t', ht', hi'.trans hi, hr' ▸ hr⟩⟩⟩

theorem Owned.filter (h : Owned k log) (q : Write → Bool) : Owned k (log.filter q) :=
  ⟨fun w hw => h.theirs w (List.mem_filter.mp hw).1, fun w hw => h.final w (List.mem_filter.mp hw).1,
    fun w hw => h.old w (List.mem_filter.mp hw).1⟩

theorem Owned.fewer (h : Owned k log) (hs : ∀ w ∈ log', w ∈ log) : Owned k log' :=
  ⟨fun w hw => h.theirs w (hs w hw), fun w hw => h.final w (hs w hw), fun w hw => h.old w (hs w hw)⟩

/-! ## What lists of operations do to a write -/

/-- Taking back only leaves writes out: all those of the tasks. -/
theorem backs_mem {l : List Task} {ev : Nat} (h : w ∈ (l.map fun x => Op.back x.id 0).foldl (Op.log ev) log) :
    w ∈ log ∧ ∀ x ∈ l, ∀ p, w.owner ≠ some (x.id, p) := by
  induction l generalizing log with
  | nil => exact ⟨h, by simp⟩
  | cons x l ih =>
    have := ih h
    have hw := List.mem_filter.mp this.1
    refine ⟨hw.1, fun y hy p ho => ?_⟩
    rcases List.mem_cons.mp hy with rfl | hy
    · simp [Write.stays, ho] at hw
    · exact this.2 y hy p ho

theorem backs_owned {l : List Task} {ev : Nat} (h : Owned k log) :
    Owned k ((l.map fun x => Op.back x.id 0).foldl (Op.log ev) log) := h.fewer fun _ hw => (backs_mem hw).1

/-- First values belong to no event. -/
theorem firsts_owned {ops : List Op} {ev : Nat} (hf : ∀ op ∈ ops, ∃ scope name n, op = .first scope name n) (h : Owned k log) :
    Owned k (ops.foldl (Op.log ev) log) := by
  induction ops generalizing log with
  | nil => exact h
  | cons op ops ih =>
    refine ih (fun op hop => hf op (by simp [hop])) ?_
    obtain ⟨scope, name, n, rfl⟩ := hf op (by simp)
    simp only [Op.log]
    split
    · exact h
    · refine ⟨fun w hw x p ho => ?_, fun w hw ho t ht ha => ?_, fun w hw ev he => ?_⟩ <;> rcases List.mem_cons.mp hw with rfl | hw
      · cases ho
      · exact h.theirs w hw x p ho
      · simp
      · exact h.final w hw ho t ht ha
      · cases he
      · exact h.old w hw ev he

theorem settles_mem {ids : List Nat} {ev : Nat} (h : w ∈ (ids.map Op.settle).foldl (Op.log ev) log) :
    ∃ w₀ ∈ log, w.event = w₀.event ∧ ((w.owner = w₀.owner ∧ ∀ x p, w₀.owner = some (x, p) → x ∉ ids) ∨
      (w.owner = none ∧ ∃ x p, w₀.owner = some (x, p) ∧ x ∈ ids)) := by
  induction ids generalizing log with
  | nil => exact ⟨w, h, rfl, .inl ⟨rfl, by simp⟩⟩
  | cons i ids ih =>
    obtain ⟨w₁, h₁, he, hc⟩ := ih h
    obtain ⟨w₀, h₀, rfl⟩ := List.mem_map.mp h₁
    refine ⟨w₀, h₀, ?_⟩
    unfold Write.settle at he hc
    cases ho : w₀.owner with
    | none =>
      simp only [ho, Option.any_none, Bool.false_eq_true, ite_false] at he hc
      rcases hc with ⟨hs, _⟩ | ⟨_, x, p, hx, _⟩
      · exact ⟨he, .inl ⟨hs, by simp⟩⟩
      · cases hx
    | some y =>
      by_cases hy : y.1 = i
      · simp only [ho, Option.any_some, hy, decide_true, ite_true] at he hc
        refine ⟨he, .inr ⟨?_, y.1, y.2, rfl, by simp [hy]⟩⟩
        rcases hc with ⟨hs, _⟩ | ⟨hs, _⟩ <;> exact hs
      · simp only [ho, Option.any_some, hy, decide_false, Bool.false_eq_true, ite_false] at he hc
        rcases hc with ⟨hs, hn⟩ | ⟨hs, x, p, hx, hm⟩
        · refine ⟨he, .inl ⟨hs, fun x p hx => ?_⟩⟩
          cases hx
          simp only [List.mem_cons, not_or]
          exact ⟨hy, hn _ _ rfl⟩
        · cases hx
          exact ⟨he, .inr ⟨hs, _, _, rfl, by simp [hm]⟩⟩

theorem gives_mem {ids : List Nat} {o part ev : Nat} (hno : o ∉ ids)
    (h : w ∈ (ids.map (Op.give · o part)).foldl (Op.log ev) log) :
    ∃ w₀ ∈ log, w.event = w₀.event ∧ ((w.owner = w₀.owner ∧ ∀ x p, w₀.owner = some (x, p) → x ∉ ids) ∨
      (w.owner = some (o, part) ∧ ∃ x p, w₀.owner = some (x, p) ∧ x ∈ ids)) := by
  induction ids generalizing log with
  | nil => exact ⟨w, h, rfl, .inl ⟨rfl, by simp⟩⟩
  | cons i ids ih =>
    simp only [List.mem_cons, not_or] at hno
    obtain ⟨w₁, h₁, he, hc⟩ := ih hno.2 h
    obtain ⟨w₀, h₀, rfl⟩ := List.mem_map.mp h₁
    refine ⟨w₀, h₀, ?_⟩
    unfold Write.give at he hc
    cases ho : w₀.owner with
    | none =>
      simp only [ho] at he hc
      rcases hc with ⟨hs, _⟩ | ⟨_, x, p, hx, _⟩
      · exact ⟨he, .inl ⟨hs, by simp⟩⟩
      · cases hx
    | some y =>
      obtain ⟨y, q⟩ := y
      by_cases hy : y = i
      · simp only [ho, hy, ite_true] at he hc
        refine ⟨he, .inr ⟨?_, y, q, rfl, by simp [hy]⟩⟩
        rcases hc with ⟨hs, _⟩ | ⟨hs, _⟩ <;> exact hs
      · simp only [ho, hy, ite_false] at he hc
        rcases hc with ⟨hs, hn⟩ | ⟨hs, x, p, hx, hm⟩
        · refine ⟨he, .inl ⟨hs, fun x p hx => ?_⟩⟩
          cases hx
          simp only [List.mem_cons, not_or]
          exact ⟨hy, hn _ _ rfl⟩
        · cases hx
          exact ⟨he, .inr ⟨hs, _, _, rfl, by simp [hm]⟩⟩

/-! ## The end of a task -/

theorem same_task (h : TasksGood k.next k.code k.all) (ha : a ∈ k.all) (hb : b ∈ k.all) (he : a.id = Task.id b) : a = b :=
  Classical.byContradiction fun hne => (apart_of_mem h.apart ha hb hne).1 he

/-- A task without others around it, or whose event was stopped, is the last of its event. -/
theorem last_of_event (hg : TasksGood k.next k.code (t :: k.tasks)) (h : Nested k.tasks n) (hr : Runs k.tasks n t) (ho : k.outer t = none) :
    ∀ x ∈ k.tasks, x.root ≠ t.root := by
  rcases hr.whole with hall | hno
  · have he : t.outers = [] := by
      cases hc : t.outers with
      | nil => rfl
      | cons o rest =>
        obtain ⟨x, hx, hi⟩ := hall o (by simp [hc])
        simp only [Control.outer, hc, List.head?_cons, Option.bind_some, List.find?_eq_none] at ho
        exact absurd hi (by simpa using ho x hx)
    intro x hx hroot
    rw [show t.root = t.id by simp [Task.root, he]] at hroot
    unfold Task.root at hroot
    cases hl : x.outers.getLast? with
    | none => exact ids hg x hx (by simpa [hl] using hroot)
    | some o =>
      simp only [hl, Option.getD_some] at hroot
      exact no_parts hg h x hx (hroot ▸ List.mem_of_getLast? hl)
  · exact hno

theorem over_owned (hg : TasksGood k.next k.code (t :: k.tasks)) (h : Nested k.tasks n) (hr : Runs k.tasks n t) (a : Answer) (ops : List Op) (out : Out)
    (ev : Nat) (hl : Owned (k.with t) (ops.foldl (Op.log ev) log)) :
    Owned (k.over t a ops out).control ((k.over t a ops out).ops.foldl (Op.log ev) log) := by
  unfold Control.over
  split
  · next o hout =>
    have hout := outer_some hout
    have hself : o.id ∉ o.outers := fun hi => by
      obtain ⟨_, _, _, pre, he⟩ := h.around o hout.1 o hout.1 hi
      have := congrArg List.length he
      simp at this
      omega
    simp only [List.foldl_append]
    generalize hgone : k.tasks.filter (fun x => !a.good && x.isIn o.id) = gone
    have hgone : ∀ x, x ∈ gone ↔ x ∈ k.tasks ∧ (!a.good && x.isIn o.id) = true := by
      intro x; rw [← hgone]; exact List.mem_filter
    have root : ∀ x ∈ t :: gone, x.root = o.root := by
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hr.around.root hout.1 hout.2
      · have := (hgone x).mp hx
        simp only [Bool.and_eq_true] at this
        exact (h.around x this.1).root hout.1 (isIn_iff.mp this.2.2)
    have ingone : ∀ x ∈ gone, x ∈ k.tasks := fun x hx => ((hgone x).mp hx).1
    rw [show (t :: gone).map (fun x => Op.give x.id o.id (o.part - 1)) = ((t :: gone).map (·.id)).map (Op.give · o.id (o.part - 1))
      by rw [List.map_map]; rfl]
    refine hl.change ⟨Nat.le_refl _, ?_⟩ fun w hw => ?_
    · intro x hx _
      obtain ⟨y, hy, rfl⟩ := List.mem_map.mp (show x ∈ List.map _ _ from hx)
      have hy := (List.mem_filter.mp hy).1
      exact .inl ⟨y, List.mem_cons_of_mem _ hy, h.there y hy, (hears_placed _ _ _ _ y).root⟩
    · have hno : o.id ∉ (t :: gone).map (·.id) := by
        intro hi
        obtain ⟨x, hx, he⟩ := List.mem_map.mp hi
        rcases List.mem_cons.mp hx with rfl | hx
        · exact ids hg o hout.1 he.symm
        · have hx := (hgone x).mp hx
          have : x = o := same_task (k := k.with t) hg (List.mem_cons_of_mem _ hx.1) (List.mem_cons_of_mem _ hout.1) he
          simp only [this, Bool.and_eq_true] at hx
          exact hself (isIn_iff.mp hx.2.2)
      obtain ⟨w₀, h₀, he, hc⟩ := gives_mem hno hw
      refine ⟨w₀, h₀, he, ?_⟩
      rcases hc with ⟨hs, hn⟩ | ⟨hs, x, p, hx, hm⟩
      · refine .inl ⟨hs, fun x p hx => ?_⟩
        obtain ⟨y, hy, rfl, hyr⟩ := hl.theirs w₀ h₀ x p hx
        have hn := hn _ _ hx
        simp only [List.map_cons, List.mem_cons, not_or] at hn
        have hy : y ∈ k.tasks := by
          rcases List.mem_cons.mp hy with rfl | hy
          · exact absurd rfl hn.1
          · exact hy
        have hp := hears_placed o.id t.job.place (k.tasks.any (·.isIn o.id)) a y
        refine ⟨_, List.mem_map_of_mem (List.mem_filter.mpr ⟨hy, ?_⟩), hp.1.symm, hp.root ▸ hyr⟩
        have : ¬(!a.good && y.isIn o.id) = true := fun hc => hn.2 (List.mem_map_of_mem ((hgone y).mpr ⟨hy, hc⟩))
        cases hg : a.good <;> cases hi : y.isIn o.id <;> simp [hg, hi] at this ⊢
      · have hp := hears_placed o.id t.job.place (k.tasks.any (·.isIn o.id)) a o
        refine .inr (.inl ⟨_, List.mem_map_of_mem (List.mem_filter.mpr ⟨hout.1, ?_⟩), o.part - 1, hp.1 ▸ hs, ?_⟩)
        · have : o.isIn o.id = false := by
            cases hi : o.isIn o.id with
            | false => rfl
            | true => exact absurd (isIn_iff.mp hi) hself
          simp [this]
        · rw [← hp.root]
          obtain ⟨y, hy, hyi, hyr⟩ := hl.theirs w₀ h₀ x p hx
          obtain ⟨z, hz, hzi⟩ := List.mem_map.mp hm
          have hzall : z ∈ (k.with t).all := by
            rcases List.mem_cons.mp hz with rfl | hz
            · exact List.mem_cons_self
            · exact List.mem_cons_of_mem _ (ingone z hz)
          have : y = z := same_task hg hy hzall (hyi.trans hzi.symm)
          rw [← hyr, this, root z hz]
  · next hout =>
    have hlast := last_of_event hg h hr hout
    simp only [List.foldl_append]
    refine hl.change ⟨Nat.le_refl _, ?_⟩ fun w hw => ?_
    · intro x hx _
      obtain ⟨y, hy, rfl⟩ := List.mem_map.mp (show x ∈ List.map _ _ from hx)
      exact .inl ⟨y, List.mem_cons_of_mem _ hy, h.there y hy, (free_placed _ _ y).root⟩
    · obtain ⟨w₀, h₀, he, hc⟩ := settles_mem (ids := [t.id]) hw
      refine ⟨w₀, h₀, he, ?_⟩
      rcases hc with ⟨hs, hn⟩ | ⟨hs, x, p, hx, hm⟩
      · refine .inl ⟨hs, fun x p hx => ?_⟩
        obtain ⟨y, hy, rfl, hyr⟩ := hl.theirs w₀ h₀ x p hx
        have hn := hn _ _ hx
        have hp := free_placed [t.id] a.outside y
        rcases List.mem_cons.mp hy with rfl | hy
        · simp at hn
        · exact ⟨_, List.mem_map_of_mem hy, hp.1.symm, hp.root ▸ hyr⟩
      · refine .inr (.inr ⟨hs, fun z hz _ => ?_⟩)
        obtain ⟨y, hy, hyi, hyr⟩ := hl.theirs w₀ h₀ x p hx
        have : y = t := same_task hg hy List.mem_cons_self (hyi.trans (List.mem_singleton.mp hm))
        obtain ⟨u, hu, rfl⟩ := List.mem_map.mp (show z ∈ List.map _ _ from hz)
        rw [← (free_placed [t.id] a.outside u).root, ← hyr, this]
        exact fun he => hlast u hu (Option.some.inj he)

/-! ## Stopping -/

theorem whole_self {which : Task → Bool} (hx : x ∈ k.tasks) (h : which x = true) : k.whole which x = true :=
  List.any_eq_true.mpr ⟨x, hx, by simp [h]⟩

theorem stop_owned (hg : TasksGood k.next k.code k.all) (hn : Nest k) (which : Task → Bool) (ev : Nat) (h : Owned k log) :
    Owned (k.stop which).control ((k.stop which).ops.foldl (Op.log ev) log) := by
  have waits : ∀ x ∈ (k.stop which).control.tasks, ∃ y ∈ k.tasks, k.whole which y = false ∧ y.id = x.id ∧ y.root = x.root := by
    intro x hx
    obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
    have hy := List.mem_filter.mp hy
    have hp := free_placed ((k.tasks.filter (k.whole which)).map (·.id)) .bug y
    exact ⟨y, hy.1, by simpa using hy.2, hp.1, hp.root⟩
  show Owned _ (((k.tasks.filter (k.whole which)).map fun x => Op.settle x.id).foldl _ _)
  rw [show ((k.tasks.filter (k.whole which)).map fun x => Op.settle x.id)
    = ((k.tasks.filter (k.whole which)).map (·.id)).map Op.settle by rw [List.map_map]; rfl]
  refine h.change ⟨Nat.le_refl _, ?_⟩ fun w hw => ?_
  · intro x hx hall
    rcases List.mem_append.mp hx with hx | hx
    · refine .inl ⟨x, List.mem_append.mpr (.inl hx), fun o ho => ?_, rfl⟩
      obtain ⟨y, hy, he⟩ := hall o ho
      obtain ⟨z, hz, _, hi, _⟩ := waits y hy
      exact ⟨z, hz, hi.trans he⟩
    · obtain ⟨y, hy, _, _, hr⟩ := waits x hx
      exact .inl ⟨y, List.mem_append.mpr (.inr hy), hn.waits.there y hy, hr⟩
  · obtain ⟨w₀, h₀, he, hc⟩ := settles_mem hw
    refine ⟨w₀, h₀, he, ?_⟩
    rcases hc with ⟨hs, hno⟩ | ⟨hs, x, p, hx, hm⟩
    · refine .inl ⟨hs, fun x p hx => ?_⟩
      obtain ⟨y, hy, rfl, hyr⟩ := h.theirs w₀ h₀ x p hx
      rcases List.mem_append.mp hy with hy | hy
      · exact ⟨y, List.mem_append.mpr (.inl hy), rfl, hyr⟩
      · have hp := free_placed ((k.tasks.filter (k.whole which)).map (·.id)) .bug y
        refine ⟨_, List.mem_append.mpr (.inr (List.mem_map_of_mem (List.mem_filter.mpr ⟨hy, ?_⟩))), hp.1.symm, hp.root ▸ hyr⟩
        cases hh : k.whole which y with
        | false => rfl
        | true => exact absurd (List.mem_map_of_mem (List.mem_filter.mpr ⟨hy, hh⟩)) (hno _ _ hx)
    · refine .inr (.inr ⟨hs, fun z hz hall hroot => ?_⟩)
      obtain ⟨y, hy, hyi, hyr⟩ := h.theirs w₀ h₀ x p hx
      obtain ⟨u, hu, hui⟩ := List.mem_map.mp hm
      have hu := List.mem_filter.mp hu
      have : y = u := same_task hg hy (List.mem_append.mpr (.inr hu.1)) (hyi.trans hui.symm)
      subst this
      have hroot : z.root = y.root := Option.some.inj (hroot.trans hyr.symm)
      rcases List.mem_append.mp hz with hz | hz
      · -- The running task goes on only if nobody of its event was stopped.
        have hrun : k.running = some z := Option.mem_toList.mp hz
        have hk : ({ k with running := none } : Control).with z = k := by cases k; cases hrun; rfl
        cases ho : z.outers with
        | nil =>
          have := last_of_event (k := { k with running := none }) (hk ▸ hg) hn.waits (hn.runs z hrun)
            (by simp [Control.outer, ho]) y hu.1
          exact this hroot.symm
        | cons o rest =>
          obtain ⟨v, hv, hvi⟩ := hall o (by simp [ho])
          obtain ⟨u, hu', hw', hui', _⟩ := waits v hv
          have := (hn.runs z hrun).around.root hu' (by simp [ho, hui', hvi])
          rw [whole_root k which (this.symm.trans hroot), hu.2] at hw'
          cases hw'
      · obtain ⟨u, _, hw', _, hur⟩ := waits z hz
        rw [whole_root k which (hur.trans hroot), hu.2] at hw'
        cases hw'

theorem stopped_owned (hg : TasksGood k.next k.code (t :: k.tasks)) (h : Nested k.tasks n) (ev : Nat) (hl : Owned (k.with t) log) :
    Owned (endStopped k t).control ((endStopped k t).ops.foldl (Op.log ev) log) := by
  let which : Task → Bool := fun x => x.root = t.root
  have whole (x : Task) (hx : ({ k with running := none } : Control).whole which x = true) : x.root = t.root := by
    obtain ⟨y, _, hy⟩ := List.any_eq_true.mp hx
    simp only [which, Bool.and_eq_true, decide_eq_true_eq] at hy
    exact hy.2.symm.trans hy.1
  have waits : ∀ x ∈ (endStopped k t).control.tasks, ∃ y ∈ k.tasks, y.root ≠ t.root ∧ y.root = x.root := by
    intro x hx
    obtain ⟨z, hz, rfl⟩ := List.mem_map.mp (show x ∈ List.map _ _ from hx)
    obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hz
    have hy := List.mem_filter.mp hy
    refine ⟨y, hy.1, fun he => ?_, (free_placed _ _ y).root.trans (free_placed _ _ _).root⟩
    have := whole_self (k := { k with running := none }) (which := which) hy.1 (by simp [which, he])
    simp only [which] at this
    simp [this] at hy
  have hops : (endStopped k t).ops
      = (t.id :: (k.tasks.filter (({ k with running := none } : Control).whole which)).map (·.id)).map Op.settle := by
    simp only [endStopped, Control.stop, List.map_cons, List.map_map]
    rfl
  rw [hops]
  refine hl.change ⟨Nat.le_refl _, ?_⟩ fun w hw => ?_
  · intro x hx _
    obtain ⟨y, hy, _, hr⟩ := waits x hx
    exact .inl ⟨y, List.mem_cons_of_mem _ hy, h.there y hy, hr⟩
  · obtain ⟨w₀, h₀, he, hc⟩ := settles_mem hw
    refine ⟨w₀, h₀, he, ?_⟩
    rcases hc with ⟨hs, hno⟩ | ⟨hs, x, p, hx, hm⟩
    · refine .inl ⟨hs, fun x p hx => ?_⟩
      obtain ⟨y, hy, rfl, hyr⟩ := hl.theirs w₀ h₀ x p hx
      have hno := hno _ _ hx
      simp only [List.mem_cons, not_or] at hno
      rcases List.mem_cons.mp hy with rfl | hy
      · exact absurd rfl hno.1
      · have hp := free_placed ((k.tasks.filter (({ k with running := none } : Control).whole which)).map (·.id)) .bug y
        have hp := hp.trans (free_placed [t.id] .bug _)
        refine ⟨_, List.mem_map_of_mem (List.mem_map_of_mem (List.mem_filter.mpr ⟨hy, ?_⟩)), hp.1.symm, hp.root ▸ hyr⟩
        cases hh : ({ k with running := none } : Control).whole which y with
        | false => rfl
        | true => exact absurd (List.mem_map_of_mem (List.mem_filter.mpr ⟨hy, hh⟩)) hno.2
    · refine .inr (.inr ⟨hs, fun z hz _ => ?_⟩)
      obtain ⟨y, hy, hyi, hyr⟩ := hl.theirs w₀ h₀ x p hx
      obtain ⟨u, _, hne, hur⟩ := waits z hz
      have : y.root = t.root := by
        rcases List.mem_cons.mp hm with hm | hm
        · rw [same_task hg hy List.mem_cons_self (hyi.trans hm)]
        · obtain ⟨v, hv, hvi⟩ := List.mem_map.mp hm
          have hv := List.mem_filter.mp hv
          rw [same_task hg hy (List.mem_cons_of_mem _ hv.1) (hyi.trans hvi.symm)]
          exact whole v hv.2
      rw [← hur, ← hyr, this]
      exact fun he => hne (Option.some.inj he)

/-! ## The other steps of a task -/

theorem there_mono (h : AllThere a t) (hs : ∀ x ∈ a, x ∈ b) : AllThere b t := fun o ho => by
  obtain ⟨x, hx, he⟩ := h o ho
  exact ⟨x, hs x hx, he⟩

theorem go_owned (hl : Owned (k.with t) log) (hp : Placed t t') : Owned (k.with t') log := by
  refine hl.keep ⟨Nat.le_refl _, fun x hx hall => ?_⟩ fun x hx => ?_
  · rcases List.mem_cons.mp hx with rfl | hx
    · exact .inl ⟨t, List.mem_cons_self, fun o ho => hall o (hp.2.1 ▸ ho), hp.root⟩
    · exact .inl ⟨x, List.mem_cons_of_mem _ hx, hall, rfl⟩
  · rcases List.mem_cons.mp hx with rfl | hx
    · exact ⟨t', List.mem_cons_self, hp.1.symm, hp.root.symm⟩
    · exact ⟨x, List.mem_cons_of_mem _ hx, rfl, rfl⟩

theorem write_owned (hg : Good (k.with t)) (hr : Runs k.tasks k.next t) (hl : Owned (k.with t) log) (part : Nat) (c : Cell) (v : What) :
    Owned (k.with t) (Op.log t.root log (.write t.id part c v)) := by
  refine ⟨?_, ?_, ?_⟩
  · intro w hw x p ho
    rcases List.mem_cons.mp hw with rfl | hw
    · cases ho; exact ⟨t, List.mem_cons_self, rfl, rfl⟩
    · exact hl.theirs w hw x p ho
  · intro w hw ho
    rcases List.mem_cons.mp hw with rfl | hw
    · cases ho
    · exact hl.final w hw ho
  · intro w hw ev hev
    rcases List.mem_cons.mp hw with rfl | hw
    · cases hev
      show t.root < k.next
      unfold Task.root
      cases he : t.outers.getLast? with
      | none => exact (hg.tasks.known t List.mem_cons_self).1
      | some o => exact hr.old o (List.mem_of_getLast? he)
    · exact hl.old w hw ev hev

/-- More tasks: new events, or parts of the one that runs -/
theorem more_owned (hr : Runs k.tasks k.next t) (h : Nested k.tasks k.next) (hl : Owned (k.with t) log) (new : List Task)
    (hn : ∀ x ∈ new, k.next ≤ x.id ∧ ((AllThere k.tasks t ∧ x.root = t.root) ∨ k.next ≤ x.root)) (more : k.next ≤ n) :
    Owned (({ k with next := n, tasks := k.tasks ++ new } : Control).with t) log := by
  refine hl.keep ⟨more, fun x hx hall => ?_⟩ fun x hx => ⟨x, ?_, rfl, rfl⟩
  · rcases List.mem_cons.mp hx with rfl | hx
    · refine .inl ⟨x, List.mem_cons_self, fun o ho => ?_, rfl⟩
      obtain ⟨y, hy, he⟩ := hall o ho
      rcases List.mem_append.mp hy with hy | hy
      · exact ⟨y, hy, he⟩
      · exact absurd (hr.old o ho) (Nat.not_lt_of_le (he ▸ (hn y hy).1))
    · have hx : x ∈ k.tasks ++ new := hx
      rcases List.mem_append.mp hx with hx | hx
      · exact .inl ⟨x, List.mem_cons_of_mem _ hx, h.there x hx, rfl⟩
      · exact (hn x hx).2.imp (fun h => ⟨t, List.mem_cons_self, h.1, h.2.symm⟩) id
  · rcases List.mem_cons.mp hx with rfl | hx
    · exact List.mem_cons_self
    · exact List.mem_cons_of_mem _ (show x ∈ k.tasks ++ new from List.mem_append.mpr (.inl hx))

/-- Pausing. `there` says that everything but the new tasks is nested. -/
theorem pause_owned (hg : TasksGood k.next k.code (t' :: k.tasks)) (there : ∀ x ∈ k.tasks, AllThere k.tasks x ∨ x.root = t'.root)
    (h : k.canWait t' = false → Nested k.tasks n) (outs : List Out) (ev : Nat) (hl : Owned (k.with t') log) :
    Owned (pause k t' outs).control ((pause k t' outs).ops.foldl (Op.log ev) log) := by
  unfold pause
  split
  · next hw =>
    refine hl.keep ⟨Nat.le_refl _, fun x hx _ => ?_⟩ fun x hx => ?_
    · rcases List.mem_append.mp (show x ∈ k.tasks ++ [_] from hx) with hx | hx
      · rcases there x hx with ht | ht
        · exact .inl ⟨x, List.mem_cons_of_mem _ hx, ht, rfl⟩
        · exact .inl ⟨t', List.mem_cons_self, canWait_there hw, ht.symm⟩
      · rw [List.mem_singleton.mp hx]
        exact .inl ⟨t', List.mem_cons_self, canWait_there hw, rfl⟩
    · rcases List.mem_cons.mp hx with rfl | hx
      · exact ⟨{ x with part := x.part + 1 }, show _ ∈ k.tasks ++ [_] from List.mem_append.mpr (.inr List.mem_cons_self), rfl, rfl⟩
      · exact ⟨x, show _ ∈ k.tasks ++ [_] from List.mem_append.mpr (.inl hx), rfl, rfl⟩
  · next hw => exact stopped_owned hg (h (by simpa using hw)) ev hl

/-- Only the scopes and the next number differ. -/
theorem Owned.scopes (hl : Owned k log) (hr : k'.running = k.running) (ht : k'.tasks = k.tasks) (hn : k.next ≤ k'.next) :
    Owned k' log := by
  have hall : k'.all = k.all := by unfold Control.all; rw [hr, ht]
  exact hl.keep ⟨hn, fun x hx ha => .inl ⟨x, hall ▸ hx, ht ▸ ha, rfl⟩⟩ fun x hx => ⟨x, hall ▸ hx, rfl, rfl⟩

theorem shut_owned (hg : TasksGood k.next k.code k.all) (hn : Nest k) (which : Scope → Bool) (ev : Nat) (h : Owned k log) :
    Owned (k.shut which).control ((k.shut which).ops.foldl (Op.log ev) log) := by
  exact stop_owned (k := k.closing which) hg ⟨hn.waits, hn.runs⟩ _ ev (h.scopes rfl rfl (Nat.le_refl _))

theorem open_owned (hg : TasksGood k.next k.code k.all) (hn : Nest k) (chain : List Nat) (kind key ev : Nat) (h : Owned k log) :
    Owned (k.openScope chain kind key).control ((k.openScope chain kind key).ops.foldl (Op.log ev) log) := by
  unfold Control.openScope
  split
  · exact h
  · split
    · exact h
    · simp only [List.foldl_append]
      refine Owned.scopes (k := (k.shut (·.isIn chain kind)).control) (firsts_owned ?_ (shut_owned hg hn _ ev h)) rfl rfl (Nat.le_succ k.next)
      intro op hop
      obtain ⟨c, _, hop⟩ := List.mem_flatMap.mp hop
      exact ⟨_, first_ops _ _ _ _ op hop⟩

theorem split_mem (t : Task) (id place : Nat) (parts : List (Nat × Val)) :
    ∀ x ∈ t.split id place parts, id ≤ x.id ∧ x.root = t.root := by
  induction parts generalizing id place with
  | nil => simp [Task.split]
  | cons y rest ih =>
    intro x hx
    rcases List.mem_cons.mp hx with rfl | hx
    · exact ⟨Nat.le_refl _, root_of (x := t) (pre := []) rfl⟩
    · have := ih _ _ x hx
      exact ⟨Nat.le_of_succ_le this.1, this.2⟩

theorem exec_owned (hg : Good (k.with t)) (h : Nested k.tasks k.next) (hr : Runs k.tasks k.next t) (hl : Owned (k.with t) log)
    (m : Mem) (i : Ins) : Owned (exec k m t i).control ((exec k m t i).ops.foldl (Op.log t.root) log) := by
  have go {t' : Task} (hp : Placed t t') : Owned (k.with t') log := go_owned hl hp
  have over (a : Answer) (out : Out) := over_owned hg.tasks h hr a [] out t.root hl
  have bug : Owned (endBug k t).control ((endBug k t).ops.foldl (Op.log t.root) log) :=
    over_owned hg.tasks h hr _ _ _ _ (hl.filter _)
  have wrote (c : Cell) (v : What) : Owned (k.with { t with place := t.place + 1 })
      (Op.log t.root log (.write t.id t.part c v)) := go_owned (write_owned hg hr hl _ c v) .rfl
  -- Pausing without new tasks
  have pauses {t' : Task} (hp : Placed t t') (hg' : Good (k.with t')) (outs : List Out) :
      Owned (pause k t' outs).control ((pause k t' outs).ops.foldl (Op.log t.root) log) :=
    pause_owned hg'.tasks (fun x hx => .inl (h.there x hx)) (fun _ => h) outs _ (go_owned hl hp)
  cases i with
  | num => exact go .rfl
  | add => simp only [exec]; split <;> first | exact go .rfl | exact bug
  | read => simp only [exec]; split <;> first | exact go .rfl | exact bug
  | peek => simp only [exec]; split <;> exact go .rfl
  | write => simp only [exec]; split <;> first | exact wrote _ _ | exact bug
  | more => simp only [exec]; (repeat' split) <;> first | exact wrote _ _ | exact bug
  | make => exact go .rfl
  | get => simp only [exec]; split <;> first | exact go .rfl | exact bug
  | set => simp only [exec]; split <;> first | exact wrote _ _ | exact bug
  | call r effect a undo =>
    let t' : Task := { t with place := t.place + 1, wait := .call k.next, into := r, undo := undo }
    have hl' : Owned (({ k with next := k.next + 1 } : Control).with t') log :=
      (go (t' := t') .rfl).scopes rfl rfl (Nat.le_succ _)
    refine pause_owned (k := { k with next := k.next + 1 }) (t' := t') (n := k.next) ?_ (fun x hx => .inl (h.there x hx)) (fun _ => h) _ _ hl'
    have hs := hg.tasks.mono (Nat.le_succ k.next)
    refine (hs.sub (List.sublist_cons_self _ _)).cons ?_ ?_
    · exact ⟨(hs.known t List.mem_cons_self).1, fun c hc => by cases hc; exact Nat.lt_succ_self _, (hs.known t List.mem_cons_self).2.2⟩
    · intro x hx
      have ha := (List.pairwise_cons.mp hg.tasks.apart).1 x hx
      refine ⟨ha.1, fun c hc hxc => ?_, ha.2.2⟩
      cases hc
      exact Nat.lt_irrefl _ ((hg.tasks.known x (List.mem_cons_of_mem _ hx)).2.1 _ hxc)
  | single r name up a undo =>
    simp only [exec]
    generalize hrun : k.called name (t.scopes.drop up) (t.regs.getD a (.num 0)) = run
    split
    · split
      · refine pauses ?_ (same_good hg ⟨?_, ?_⟩).1 _ <;> first | exact .rfl | simp
      · refine pauses ?_ (same_good hg ⟨?_, ?_⟩).1 _ <;> first | exact .rfl | simp
    · split
      · exact bug
      · next hc =>
        let new : Task :=
          { id := k.next, job := run.1, scopes := t.scopes.drop up, ver := t.ver, fn := name
            regs := newRegs run.2, wait := .got (.ok run.2) }
        have hl' := go_owned (t' := { t with place := t.place + 1, wait := .run k.next, into := r, undo := undo })
          (more_owned hr h hl [new] (by simp [new, Task.root]) (Nat.le_succ _)) .rfl
        have hg' := (same_good (t' := { t with place := t.place + 1, wait := .run k.next, into := r, undo := undo })
          (single_adds (v := run.2) (job := run.1) hg (by assumption) hc).1 ⟨.rfl, by simp⟩).1
        refine pause_owned (k := { k with next := k.next + 1, tasks := k.tasks ++ [new] }) (n := k.next + 1) hg'.tasks ?_
          (fun _ => h.event rfl rfl) _ _ hl'
        intro x hx
        rcases List.mem_append.mp hx with hx | hx
        · exact .inl (there_mono (h.there x hx) fun y hy => List.mem_append.mpr (.inl hy))
        · rw [List.mem_singleton.mp hx]
          exact .inl fun o ho => (by cases ho)
  | together r parts undo =>
    simp only [exec]
    split
    · exact bug
    · next hc =>
      split
      · exact stopped_owned hg.tasks h _ hl
      · next hw =>
        have hw := yes hw
        let t' : Task := { t with place := t.place + 1, wait := .parts, into := r, undo := undo }
        let new := t.split k.next 0 (parts.map fun x => (x.1, t.regs.getD x.2 (.num 0)))
        have hnew := split_mem t k.next 0 (parts.map fun x => (x.1, t.regs.getD x.2 (.num 0)))
        have hg' := (same_good (t' := t') (together_adds hg (fun a => t.regs.getD a (.num 0)) hc hw).1 ⟨.rfl, by simp [t']⟩).1
        have hl' := go_owned (t' := t') (more_owned hr h hl new (n := k.next + parts.length)
          (fun x hx => ⟨(hnew x hx).1, .inl ⟨canWait_there hw, (hnew x hx).2⟩⟩) (Nat.le_add_right _ _)) .rfl
        refine pause_owned (k := { k with next := k.next + parts.length, tasks := k.tasks ++ new }) (n := 0) hg'.tasks ?_ ?_ _ _ hl'
        · intro x hx
          rcases List.mem_append.mp hx with hx | hx
          · exact .inl (there_mono (h.there x hx) fun y hy => List.mem_append.mpr (.inl hy))
          · exact .inr (hnew x hx).2
        · intro hno
          have : ({ k with next := k.next + parts.length, tasks := k.tasks ++ new } : Control).canWait t' = true := by
            simp only [Control.canWait, Bool.and_eq_true] at hw ⊢
            refine ⟨hw.1, List.all_eq_true.mpr fun o ho => ?_⟩
            have := List.all_eq_true.mp hw.2 o ho
            rw [List.any_append, this]
            rfl
          rw [this] at hno
          cases hno
  | enter up kind key =>
    simp only [exec]
    split
    · exact stopped_owned hg.tasks h _ hl
    · split
      · have hl' : Owned (({ k with next := k.next + 1 } : Control).with t) log := hl.scopes rfl rfl (Nat.le_succ _)
        exact over_owned (k := { k with next := k.next + 1 }) (hg.tasks.mono (Nat.le_succ _)) h hr _ _ _ _ (hl'.filter _)
      · have hk : TasksGood k.next k.code (k.with t).all := hg.tasks
        have := open_owned (k := k.with t) hk ⟨h, fun x hx => by cases hx; exact hr⟩ (t.scopes.drop up) kind key t.root hl
        rw [open_with, open_with_ops] at this
        exact go_owned (k := (k.openScope (t.scopes.drop up) kind key).control) this .rfl
  | exit up kind =>
    have := shut_owned (k := k.with t) hg.tasks ⟨h, fun x hx => by cases hx; exact hr⟩ (·.isIn (t.scopes.drop up) kind) t.root hl
    exact go_owned (k := (k.shut (·.isIn (t.scopes.drop up) kind)).control) this .rfl
  | forget up kind key =>
    simp only [exec]
    split
    · exact stopped_owned hg.tasks h _ hl
    · have := shut_owned (k := k.with t) hg.tasks ⟨h, fun x hx => by cases hx; exact hr⟩
        (fun s => s.isIn (t.scopes.drop up) kind && s.key = key) t.root hl
      exact go_owned (k := (k.shut fun s => s.isIn (t.scopes.drop up) kind && s.key = key).control) this .rfl
  | undo => exact go_owned (backs_owned hl) .rfl
  | tell what a => exact go_owned hl .rfl
  | quit =>
    simp only [exec]
    split
    · exact over_owned hg.tasks h hr _ _ _ _ (backs_owned hl)
    · exact stopped_owned hg.tasks h _ hl
  | done a =>
    refine over_owned hg.tasks h hr _ _ _ _ ?_
    split
    · split
      · exact write_owned hg hr hl _ _ _
      · exact hl
    · exact hl
  | fail => exact over _ _
  | bug => exact bug

/-! ## Every step -/

theorem tidy_owned {p : Plan} {ev : Nat} (h : Owned p.control (p.ops.foldl (Op.log ev) log)) :
    Owned p.tidy.control (p.tidy.ops.foldl (Op.log ev) log) := by
  unfold Plan.tidy
  split
  · exact h
  · simp only [List.foldl_append]
    exact (h.filter _).scopes rfl rfl (Nat.le_refl _)

theorem resume_owned (hg : Good (k.with t)) (h : Nested k.tasks k.next) (hr : Runs k.tasks k.next t) (hl : Owned (k.with t) log)
    (a : Answer) : Owned (resume k t a).control ((resume k t a).ops.foldl (Op.log t.root) log) := by
  cases a with
  | ok v => exact go_owned hl .rfl
  | failed =>
    simp only [resume]
    split
    · exact over_owned hg.tasks h hr _ _ _ _ (backs_owned hl)
    · exact go_owned hl .rfl
  | undone => exact over_owned hg.tasks h hr _ _ _ _ (backs_owned hl)
  | bug => exact over_owned hg.tasks h hr _ _ _ _ (hl.filter _)

theorem taken_owned (hg : Good k) (hn : Nested k.tasks n) (hr : k.running = none) (ht : t ∈ k.tasks) (hl : Owned k log) :
    Owned (({ k with tasks := k.tasks.filter (·.id ≠ t.id) } : Control).with t) log := by
  have hall : k.all = k.tasks := by simp [Control.all, hr]
  refine ⟨?_, ?_, hl.old⟩
  · intro w hw x p ho
    obtain ⟨y, hy, hi, he⟩ := hl.theirs w hw x p ho
    rw [hall] at hy
    by_cases hc : y.id = t.id
    · exact ⟨t, List.mem_cons_self, hc ▸ hi, same_task hg.tasks (hall ▸ hy) (hall ▸ ht) hc ▸ he⟩
    · exact ⟨y, List.mem_cons_of_mem _ (List.mem_filter.mpr ⟨hy, by simpa using hc⟩), hi, he⟩
  · intro w hw ho x hx _
    have hx : x ∈ k.tasks := by
      rcases List.mem_cons.mp hx with rfl | hx
      · exact ht
      · exact (List.mem_filter.mp hx).1
    exact hl.final w hw ho x (hall ▸ hx) (hn.there x hx)

theorem start_owned (hr : k.running = none) (hl : Owned k log) (scope fn : Nat) (job : Job) (input : Val) (ev : Nat) :
    Owned (k.start scope fn job input).control ((k.start scope fn job input).ops.foldl (Op.log ev) log) := by
  rw [start_ops]
  unfold Control.start
  split
  · split
    · have hall : k.all = k.tasks := by simp [Control.all, hr]
      refine hl.keep ⟨Nat.le_succ _, fun x hx ha => ?_⟩ fun x hx => ⟨x, List.mem_cons_of_mem _ (hall ▸ hx), rfl, rfl⟩
      rcases List.mem_cons.mp hx with rfl | hx
      · exact .inr (Nat.le_refl _)
      · exact .inl ⟨x, hall ▸ hx, ha, rfl⟩
    · exact hl
  · exact hl

theorem outside_owned (hg : Good k) (hn : Nest k) (hr : k.running = none) (first : k.nextAfter = none) (hl : Owned k log) (s : Step) :
    Owned (k.outside s).control ((k.outside s).ops.foldl (Op.log (k.event s)) log) := by
  have goes {t : Task} (ht : t ∈ k.tasks) (hw : t.wait ≠ .parts) (a : Answer) (he : k.event s = t.root) :
      let p := (resume { k with tasks := k.tasks.filter (·.id ≠ t.id) } t a).tidy
      Owned p.control (p.ops.foldl (Op.log (k.event s)) log) :=
    have := taken_nest hn.waits ht hw
    he ▸ tidy_owned (resume_owned (taken_good hg hr ht).1 this.1 this.2 (taken_owned hg hn.waits hr ht hl) a)
  cases s with
  | event => exact start_owned hr hl ..
  | wake id =>
    simp only [Control.outside]
    split
    · next t hf =>
      split
      · next hw => exact goes (List.mem_of_find?_eq_some hf) (by simp [hw]) _ (by
        have hy : t.ready = true := by unfold Task.ready; rw [hw]
        simp [Control.event, Control.acts, hr, first, hf, Option.filter_some, hy])
      · exact hl
    · exact hl
  | answer call a =>
    simp only [Control.outside]
    split
    · next hf =>
      have hw := List.find?_some hf
      simp only [decide_eq_true_eq] at hw
      exact goes (List.mem_of_find?_eq_some hf) (by simp [hw]) _ (by simp only [Control.event, Control.acts, hr, first, hf]; rfl)
    · exact hl
  | refresh scope name =>
    simp only [Control.outside]
    split
    · split
      · exact hl
      · apply tidy_owned
        simp only [Plan.andThen, List.foldl_append]
        exact start_owned (k := (k.stop (·.fetches scope name)).control) hr (stop_owned hg.tasks hn _ _ hl) ..
    · exact start_owned hr hl ..
  | leave scope name =>
    have he := leave_ops k scope name
    apply tidy_owned
    rw [he.1]
    exact (stop_owned hg.tasks hn _ _ hl).scopes he.2.2.1 he.2.1 he.2.2.2
  | entry scope kind key shown =>
    have he := entry_tasks k scope kind key shown
    show Owned (k.entry ..).control ((k.entry ..).ops.foldl _ log)
    rw [he.2.2.2.2]
    exact hl.scopes he.2.1 he.1 he.2.2.2.1
  | on scope fn =>
    simp only [Control.outside]
    split
    · exact start_owned hr hl ..
    · exact hl
  | forget kept held => exact tidy_owned (shut_owned hg.tasks hn _ _ hl)
  | load new now =>
    simp only [Control.outside]
    apply tidy_owned
    unfold Control.load
    simp only
    split
    · exact hl
    · simp only [List.foldl_append, List.foldl_cons]
      refine Owned.scopes (firsts_owned ?_ ((stop_owned hg.tasks hn _ _ hl).filter _)) rfl rfl (Nat.le_succ _)
      intro op hop
      obtain ⟨c, _, hop⟩ := List.mem_flatMap.mp hop
      exact ⟨_, first_ops _ _ _ _ op hop⟩
  | go => exact hl
  | move => exact hl
  | cut => exact hl
  | cancel => exact hl
  | put => exact hl
  | fetch => exact hl

theorem put_owned (hl : Owned k log) (scope name : Nat) (n : Int) (ev : Nat) : Owned k ((k.put scope name n).foldl (Op.log ev) log) := by
  unfold Control.put
  split
  · exact firsts_owned (ops := [.first scope name n]) (by simp) (hl.filter _)
  · exact hl

theorem own_owned (hg : Good k) (hn : Nest k) (hr : k.running = none) (hl : Owned k log) (s : Step) (hs : k.own s = some p) (ev : Nat) :
    Owned p.control (p.ops.foldl (Op.log ev) log) := by
  cases s with
  | cancel => cases hs; exact tidy_owned (stop_owned hg.tasks hn _ _ hl)
  | put => cases hs; exact put_owned hl ..
  | fetch scope name loading =>
    cases hs
    split
    · exact hl
    · simp only [List.foldl_append]
      refine start_owned hr ?_ ..
      cases loading with
      | none => exact hl
      | some x => exact put_owned hl ..
  | _ => cases hs

theorem step_owned {e : Engine} (hg : Good e.control) (hn : Nest e.control) (hl : Owned e.control log) (s : Step) :
    Owned (e.step s).1.control (e.log log s) := by
  have acted : Owned (act e.control e.mem s).control ((act e.control e.mem s).ops.foldl (Op.log (e.control.event s)) log) := by
    unfold act
    split
    · next t hr =>
      split
      · next hs =>
        subst hs
        split
        · have hk : ({ e.control with running := none } : Control).with t = e.control := by
            cases hc : e.control; simp only [hc] at hr; simp [hr]
          have := exec_owned (k := { e.control with running := none }) (hk ▸ hg) hn.waits (hn.runs t hr) (hk ▸ hl) e.mem
          simp only [Control.event, Control.acts, hr, ite_true, Option.map_some, Option.getD_some]
          exact tidy_owned (this _)
        · exact hl
      · exact hl
    · next hr =>
      split
      · next ho => exact own_owned hg hn hr hl s ho _
      split
      · next scope fn _ =>
        split
        · exact start_owned (k := { e.control with due := e.control.due.erase (scope, fn) }) hr (hl.scopes rfl rfl (Nat.le_refl _)) ..
        · exact hl
      · next hd => exact outside_owned hg hn hr hd hl s
  have planned : Owned (plan e.control e.mem s).control ((plan e.control e.mem s).ops.foldl (Op.log (e.control.event s)) log) :=
    acted.scopes rfl rfl (Nat.le_refl _)
  cases s with
  | move i j =>
    simp only [Engine.step, Engine.log]
    split
    · refine ⟨fun w hw x p ho => ?_, fun w hw ho t ht hall => ?_, fun w hw => ?_⟩
      · obtain ⟨w₀, h₀, rfl⟩ := List.mem_map.mp hw
        obtain ⟨t, ht, h⟩ := hl.theirs w₀ h₀ x p ho
        exact ⟨t.move _, by rw [move_all]; exact List.mem_map_of_mem ht, h⟩
      · obtain ⟨w₀, h₀, rfl⟩ := List.mem_map.mp hw
        rw [move_all] at ht
        obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
        refine hl.final w₀ h₀ ho x hx fun o hi => ?_
        obtain ⟨y, hy, he⟩ := hall o hi
        obtain ⟨z, hz, rfl⟩ := List.mem_map.mp hy
        exact ⟨z, hz, he⟩
      · obtain ⟨w₀, h₀, rfl⟩ := List.mem_map.mp hw
        exact hl.old w₀ h₀
    · exact hl
  | cut n =>
    simp only [Engine.step, Engine.log]
    split
    · exact hl.filter _
    · exact hl
  | _ => exact planned

theorem run_owned {e : Engine} (hg : Good e.control) (ht : Tidy e.control) (hn : Nest e.control) (hl : Owned e.control log)
    (steps : List Step) : Owned (e.run steps).control (e.history log steps) := by
  induction steps generalizing e log with
  | nil => exact hl
  | cons s rest ih =>
    have hs := step_good hg ht s
    exact ih hs.1.1 hs.2 (step_nest hg hn s) (step_owned hg hn hl s)

/-! ## The theorem -/

/-- A step in which this task goes on with a failure that it answers with `else undo`, its own or that of a part -/
def Undoes (t : Task) (s : Step) : Prop :=
  s = .wake t.id ∧ (t.wait = .got .undone ∨ t.wait = .got .failed ∧ t.undo = true) ∨
  ∃ c, s = .answer c none ∧ t.wait = .call c ∧ t.undo = true

theorem begins_owned (m : Module) : Owned (Engine.begin m).control m.begins :=
  firsts_owned (fun op hop => ⟨1, first_ops _ _ _ _ op hop⟩) ⟨by simp, by simp, by simp⟩

theorem history_owned (m : Module) (steps : List Step) :
    Owned ((Engine.begin m).run steps).control ((Engine.begin m).history m.begins steps) :=
  run_owned (begin_good m).1 (begin_good m).2 (begin_nest m) (begins_owned m) steps

/-- No other operation brings a write of an event. -/
theorem events_mem {ops : List Op} {ev : Nat} (hno : ∀ op ∈ ops, ∀ task part c v, op ≠ .write task part c v) {log : Log}
    (hw : w ∈ ops.foldl (Op.log ev) log) : w.event = none ∨ ∃ w₀ ∈ log, w₀.event = w.event := by
  induction ops generalizing log with
  | nil => exact .inr ⟨w, hw, rfl⟩
  | cons op ops ih =>
    refine (ih (fun op hop => hno op (by simp [hop])) hw).elim .inl fun ⟨w₁, h₁, he⟩ => ?_
    cases op with
    | write task part c v => exact absurd rfl (hno _ (by simp) task part c v)
    | make => exact .inr ⟨w₁, h₁, he⟩
    | back => exact .inr ⟨w₁, (List.mem_filter.mp h₁).1, he⟩
    | first scope name n =>
      simp only [Op.log] at h₁
      split at h₁
      · exact .inr ⟨w₁, h₁, he⟩
      · rcases List.mem_cons.mp h₁ with rfl | h₁
        · exact .inl he.symm
        · exact .inr ⟨w₁, h₁, he⟩
    | settle =>
      obtain ⟨w₀, h₀, rfl⟩ := List.mem_map.mp h₁
      refine .inr ⟨w₀, h₀, he ▸ ?_⟩
      unfold Write.settle; split <;> rfl
    | give =>
      obtain ⟨w₀, h₀, rfl⟩ := List.mem_map.mp h₁
      refine .inr ⟨w₀, h₀, he ▸ ?_⟩
      unfold Write.give; (repeat' split) <;> rfl
    | keep => exact .inr ⟨w₁, (List.mem_filter.mp h₁).1, he⟩

/-- Taking back what all tasks of an event wrote leaves nothing of it, while they are there. -/
theorem backs_all (hl : Owned k log) (ht : t ∈ k.all) (hall : AllThere k.tasks t) {l : List Task}
    (hall' : ∀ x ∈ k.all, x.root = t.root → x ∈ l) {ev : Nat} (hw : w ∈ (l.map fun x => Op.back x.id 0).foldl (Op.log ev) log) :
    w.event ≠ some t.root := by
  intro he
  obtain ⟨hw, hno⟩ := backs_mem hw
  cases ho : w.owner with
  | none => exact hl.final w hw ho t ht hall he.symm
  | some y =>
    obtain ⟨y, p⟩ := y
    obtain ⟨x, hx, rfl, hxr⟩ := hl.theirs w hw y p ho
    exact hno x (hall' x hx (Option.some.inj (hxr.trans he))) p ho

/-- **When an event is undone, nothing of it is left**: no write that it or any of its parts ever made, however long ago these ended,
and whichever of them it was that failed. What a cell holds then is in `state_is_history`. -/
theorem undo_is_whole (m : Module) (before : List Step) (s : Step) :
    let e := (Engine.begin m).run before
    e.control.running = none → e.control.nextAfter = none → t ∈ e.control.tasks → Undoes t s →
    ∀ w ∈ e.log ((Engine.begin m).history m.begins before) s, w.event ≠ some t.root := by
  intro e idle first ht hs w hw
  have h : Reached e := ⟨m, before, rfl⟩
  have hl : Owned e.control ((Engine.begin m).history m.begins before) := history_owned m before
  generalize (Engine.begin m).history m.begins before = log at hl hw
  have hg := h.good.1
  have hall : e.control.all = e.control.tasks := by simp [Control.all, idle]
  let k : Control := { e.control with tasks := e.control.tasks.filter (·.id ≠ t.id) }
  -- The step takes back all writes of the event first.
  have back : ∃ ops, (act e.control e.mem s).ops = k.backs t ++ ops ∧ ∀ op ∈ ops, ∀ task part c v, op ≠ .write task part c v := by
    have undone : ∃ ops, (endUndone k t).tidy.ops = k.backs t ++ ops ∧ ∀ op ∈ ops, ∀ task part c v, op ≠ .write task part c v := by
      have he : ∃ ops, (endUndone k t).ops = k.backs t ++ ops ∧ ∀ op ∈ ops, ∀ task part c v, op ≠ .write task part c v := by
        unfold endUndone Control.over
        split
        · refine ⟨_, rfl, fun op hop => ?_⟩
          obtain ⟨_, _, rfl⟩ := List.mem_map.mp hop
          simp
        · exact ⟨_, rfl, by simp⟩
      obtain ⟨ops, he, hno⟩ := he
      unfold Plan.tidy
      split
      · exact ⟨ops, he, hno⟩
      · refine ⟨ops ++ [.keep _], by simp only [he, List.append_assoc]; rfl, fun op hop => ?_⟩
        rcases List.mem_append.mp hop with hop | hop
        · exact hno op hop
        · rw [List.mem_singleton.mp hop]; simp
    have one {x : Task} (hx : x ∈ e.control.tasks) (he : x.id = t.id) : x = t :=
      same_task hg.tasks (hall ▸ hx) (hall ▸ ht) he
    clear hw
    rcases hs with ⟨rfl, hw⟩ | ⟨c, rfl, hw, hu⟩
    · have hf : e.control.tasks.find? (·.id = t.id) = some t := by
        cases hf : e.control.tasks.find? (·.id = t.id) with
        | none => exact absurd rfl (by simpa using List.find?_eq_none.mp hf t ht : ¬t.id = t.id)
        | some x => rw [one (List.mem_of_find?_eq_some hf) (by simpa using List.find?_some hf)]
      simp only [act, idle, first, Control.outside, hf]
      rcases hw with hw | ⟨hw, hu⟩
      · simp only [hw, resume]; exact undone
      · simp only [hw, resume, hu, ite_true]; exact undone
    · have hf : e.control.tasks.find? (·.wait = .call c) = some t := by
        cases hf : e.control.tasks.find? (·.wait = .call c) with
        | none => exact absurd hw (by simpa using List.find?_eq_none.mp hf t ht)
        | some x => rw [one_waits hg (List.mem_of_find?_eq_some hf) ht (by simpa using List.find?_some hf) hw]
      simp only [act, idle, first, Control.outside, hf, resume, hu, ite_true]
      exact undone
  obtain ⟨ops, hops, hno⟩ := back
  have hlog : e.log log s = (act e.control e.mem s).ops.foldl (Op.log (e.control.event s)) log := by
    rcases hs with ⟨rfl, _⟩ | ⟨_, rfl, _⟩ <;> rfl
  rw [hlog, hops, List.foldl_append] at hw
  intro hc
  obtain ⟨w₀, h₀, he⟩ := (events_mem hno hw).resolve_left (by simp [hc])
  refine backs_all hl (hall ▸ ht) (h.nest.waits.there t ht) (l := t :: k.tasks.filter (·.root = t.root)) ?_ h₀ (he.trans hc)
  intro x hx hr
  by_cases hi : x.id = t.id
  · rw [same_task hg.tasks hx (hall ▸ ht) hi]; exact List.mem_cons_self
  · exact List.mem_cons_of_mem _ (List.mem_filter.mpr ⟨List.mem_filter.mpr ⟨hall ▸ hx, by simpa using hi⟩, by simpa using hr⟩)

/-- **After `undo`, nothing of the event is left either, and the task goes on.** That is so for a part too: what the tasks around
it and the other parts changed is gone as well. The event must still be there: when it was stopped around the task because a
scope closed, the writes of the others are final already. -/
theorem undo_goes_on (m : Module) (before : List Step) :
    let e := (Engine.begin m).run before
    e.control.running = some t → e.control.fetch t = some .undo → AllThere e.control.tasks t →
    (e.step .go).1.control.running = some { t with place := t.place + 1 } ∧
      ∀ w ∈ e.log ((Engine.begin m).history m.begins before) .go, w.event ≠ some t.root := by
  intro e hr hf hall
  have h : Reached e := ⟨m, before, rfl⟩
  have hl : Owned e.control ((Engine.begin m).history m.begins before) := history_owned m before
  generalize (Engine.begin m).history m.begins before = log at hl
  have ht : t ∈ e.control.all := by simp [Control.all, hr]
  have ha : act e.control e.mem .go = { control := e.control.with { t with place := t.place + 1 }, ops := e.control.backs t } := by
    rw [act_task hr hf]
    rfl
  constructor
  · show (act e.control e.mem .go).control.running = _
    rw [ha]
  · intro w hw
    have hw : w ∈ (act e.control e.mem .go).ops.foldl (Op.log (e.control.event .go)) log := hw
    rw [ha] at hw
    refine backs_all hl ht hall (fun x hx hxr => ?_) hw
    rcases List.mem_append.mp hx with hx | hx
    · simp only [hr, Option.toList_some, List.mem_singleton] at hx
      simp [hx]
    · exact List.mem_cons_of_mem _ (List.mem_filter.mpr ⟨hx, by simpa using hxr⟩)

/-- `else undo` in a part goes outwards: the task around it goes on with that, and so it's undone too. -/
theorem undo_goes_out (h : Nested k.tasks n) (ho : k.outer t = some o) :
    ∃ x ∈ (endUndone k t).control.tasks, x.id = o.id ∧ x.outers = o.outers ∧ x.wait = .got .undone := by
  have hout := outer_some ho
  have hself : o.isIn o.id = false := by
    cases hi : o.isIn o.id with
    | false => rfl
    | true =>
      obtain ⟨_, _, _, pre, he⟩ := h.around o hout.1 o hout.1 (isIn_iff.mp hi)
      have := congrArg List.length he
      simp at this
      omega
  unfold endUndone Control.over
  rw [ho]
  refine ⟨_, List.mem_map_of_mem (List.mem_filter.mpr ⟨hout.1, by simp [hself]⟩), ?_⟩
  simp [Task.hears]

end Drip.Live
