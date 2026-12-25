import Drip.Live.Proof

/-! Cleanup can't be seen.

Two engines take the same steps, and only the second one also cleans up. `Alike p` says that they differ in nothing but
the numbers of rows: `p` gives the row in the first engine for one in the second. -/

namespace Drip.Live

variable {p : Nat → Nat}

/-! ## Moving -/

def Op.move (p : Nat → Nat) : Op → Op
  | .write task part c v => .write task part (c.move p) (v.move p)
  | .make => .make
  | .back task part => .back task part
  | .settle task => .settle task
  | .give task to part => .give task to part
  | .keep q => .keep q
  | .first scope name n => .first scope name n

def Plan.move (p : Nat → Nat) (x : Plan) : Plan := ⟨x.control.move p, x.ops.map (·.move p), x.outs⟩

def Inj (p : Nat → Nat) : Prop := ∀ a b, p a = p b → a = b

theorem Inj.val (h : Inj p) {a b : Val} : a.move p = b.move p ↔ a = b := by
  constructor
  · cases a <;> cases b <;> simp only [Val.move] <;> intro e
    · exact e
    · cases e
    · cases e
    · injection e with e; rw [h _ _ e]
  · exact congrArg _

theorem Inj.cell (h : Inj p) {a b : Cell} : a.move p = b.move p ↔ a = b := by
  constructor
  · cases a <;> cases b <;> simp only [Cell.move] <;> intro e
    · exact e
    · cases e
    · cases e
    · injection e with e e'; rw [h _ _ e, e']
  · exact congrArg _

theorem Inj.job (h : Inj p) {a b : Job} : a.move p = b.move p ↔ a = b := by
  constructor
  · cases a <;> cases b <;> simp [Job.move, h.val]
  · exact congrArg _

theorem move_shown (p : Nat → Nat) (v : Val) : (v.move p).shown = v.shown := by cases v <;> rfl

theorem reg_move (p : Nat → Nat) (regs : List Val) (a : Nat) :
    (regs.map (·.move p)).getD a (.num 0) = (regs.getD a (.num 0)).move p := by
  simp only [List.getD_eq_getElem?_getD, List.getElem?_map]
  cases regs[a]? <;> rfl

theorem set_move (p : Nat → Nat) (regs : List Val) (r : Nat) (v : Val) :
    (regs.map (·.move p)).set r (v.move p) = (regs.set r v).map (·.move p) := (List.map_set ..).symm

theorem free_move (p : Nat → Nat) (over : List Nat) (a : Answer) (t : Task) :
    (t.move p).free over (a.move p) = (t.free over a).move p := by
  obtain ⟨_, _, _, _, _, _, _, _, w, _, _, _⟩ := t
  cases w <;> simp only [Task.free, Task.move, Wait.move] <;> split <;> rfl

theorem isLive_move (p : Nat → Nat) (k : Control) (n : Nat) : (k.move p).isLive n = k.isLive n := rfl

theorem find_move {q : Task → Bool} (h : ∀ t, q (Task.move p t) = q t) (l : List Task) :
    (l.map (·.move p)).find? q = (l.find? q).map (·.move p) := by
  rw [List.find?_map]
  congr 2
  funext t
  exact h t

theorem find_both {q r : Task → Bool} (h : ∀ t, q (Task.move p t) = r t) (l : List Task) :
    (l.map (·.move p)).find? q = (l.find? r).map (·.move p) := by
  rw [List.find?_map, show q ∘ (·.move p) = r from funext h]

theorem filter_move {q : Task → Bool} (h : ∀ t, q (Task.move p t) = q t) (l : List Task) :
    (l.map (·.move p)).filter q = (l.filter q).map (·.move p) := by
  rw [List.filter_map]
  congr 2
  funext t
  exact h t

theorem any_move {q : Task → Bool} (h : ∀ t, q (Task.move p t) = q t) (l : List Task) :
    (l.map (·.move p)).any q = l.any q := by
  rw [List.any_map]
  congr 1
  funext t
  exact h t

theorem stopped_move (p : Nat → Nat) (t : Task) : (t.move p).stopped = t.stopped := by
  obtain ⟨_, _, _, _, _, _, _, _, w, _, _, _⟩ := t
  cases w <;> rfl

/-- `r` picks the tasks that `q` picks after rows changed places. -/
theorem whole_move (p : Nat → Nat) (k : Control) {q r : Task → Bool} (h : ∀ t, q (Task.move p t) = r t) (t : Task) :
    (k.move p).whole q (t.move p) = k.whole r t := by
  unfold Control.whole
  rw [show (k.move p).tasks = k.tasks.map (·.move p) from rfl, List.any_map]
  congr 1
  funext x
  exact congrArg (· && decide (x.root = t.root)) (h x)

theorem stop_both (p : Nat → Nat) (k : Control) {q r : Task → Bool} (h : ∀ t, q (Task.move p t) = r t) :
    (k.move p).stop q = (k.stop r).move p := by
  have hw (l : List Task) : (l.map (·.move p)).filter ((k.move p).whole q) = (l.filter (k.whole r)).map (·.move p) := by
    rw [List.filter_map]
    congr 2
    funext t
    exact whole_move p k h t
  have hn (l : List Task) : (l.map (·.move p)).filter (!(k.move p).whole q ·) = (l.filter (!k.whole r ·)).map (·.move p) := by
    rw [List.filter_map]
    congr 2
    funext t
    simp only [Function.comp, whole_move p k h t]
  have gone : (k.move p).tasks.filter ((k.move p).whole q) = (k.tasks.filter (k.whole r)).map (·.move p) := hw _
  have left : (k.move p).tasks.filter (!(k.move p).whole q ·) = (k.tasks.filter (!k.whole r ·)).map (·.move p) := hn _
  have ids : ((k.tasks.filter (k.whole r)).map (·.move p)).map (·.id) = (k.tasks.filter (k.whole r)).map (·.id) := by
    rw [List.map_map]; rfl
  have outs (t : Task) : (t.move p).stopped = t.stopped := by
    obtain ⟨_, _, _, _, _, _, _, _, w, _, _, _⟩ := t
    cases w <;> rfl
  unfold Control.stop Plan.move
  simp only [gone, left, ids]
  congr 1
  · unfold Control.move
    simp only [List.map_map]
    congr 1
    apply List.map_congr_left
    intro t _
    exact free_move p _ .bug t
  · simp only [List.map_map]
    apply List.map_congr_left
    intro t _
    rfl
  · rw [List.flatMap_map]
    simp only [outs]

theorem stop_move (p : Nat → Nat) (k : Control) {q : Task → Bool} (h : ∀ t, q (Task.move p t) = q t) :
    (k.move p).stop q = (k.stop q).move p := stop_both p k h

theorem hears_move (p : Nat → Nat) (o place : Nat) (left : Bool) (a : Answer) (t : Task) :
    (t.move p).hears o place left (a.move p) = (t.hears o place left a).move p := by
  unfold Task.hears
  show (if t.id = o then _ else _) = _
  split
  · cases a <;> simp only [Answer.move, Task.move, set_move, Wait.move]
    split <;> rfl
  · rfl

theorem outer_move (p : Nat → Nat) (k : Control) (t : Task) : (k.move p).outer (t.move p) = (k.outer t).map (·.move p) := by
  unfold Control.outer
  show t.outers.head?.bind _ = _
  cases t.outers.head? with
  | none => rfl
  | some o => exact find_move (fun _ => rfl) _

theorem good_move (p : Nat → Nat) (a : Answer) : (a.move p).good = a.good := by cases a <;> rfl
theorem outside_move (p : Nat → Nat) (a : Answer) : (a.move p).outside = a.outside.move p := by cases a <;> rfl

theorem over_move (p : Nat → Nat) (k : Control) (t : Task) (a : Answer) (ops : List Op) (out : Out) :
    (k.move p).over (t.move p) (a.move p) (ops.map (·.move p)) out = (k.over t a ops out).move p := by
  unfold Control.over
  rw [outer_move]
  cases k.outer t with
  | some o =>
    have gone : (k.move p).tasks.filter (fun x => !a.good && x.isIn o.id)
        = (k.tasks.filter fun x => !a.good && x.isIn o.id).map (·.move p) := filter_move (fun _ => rfl) _
    have left : (k.move p).tasks.filter (fun x => a.good || !x.isIn o.id)
        = (k.tasks.filter fun x => a.good || !x.isIn o.id).map (·.move p) := filter_move (fun _ => rfl) _
    have any : (k.move p).tasks.any (·.isIn o.id) = k.tasks.any (·.isIn o.id) := any_move (fun _ => rfl) _
    have place : (t.move p).job.place = t.job.place := by
      obtain ⟨_, j, _, _, _, _, _, _, _, _, _, _⟩ := t
      cases j <;> rfl
    simp only [Option.map_some, good_move, show (o.move p).id = o.id from rfl, gone, left, any, place]
    unfold Plan.move
    congr 1
    · unfold Control.move
      simp only [List.map_map, Option.map_none]
      congr 1
      exact List.map_congr_left fun x _ => hears_move p _ _ _ a x
    · simp only [List.map_append, List.map_map, List.map_cons]
      rfl
    · rw [List.flatMap_map]
      simp only [stopped_move]
  | none =>
    simp only [Option.map_none, outside_move]
    unfold Plan.move Control.move
    simp only [List.map_map, Option.map_none, List.map_append, List.map_cons, List.map_nil, Op.move]
    congr 2
    exact List.map_congr_left fun x _ => free_move p _ _ x

theorem bug_move (p : Nat → Nat) (k : Control) (t : Task) : endBug (k.move p) (t.move p) = (endBug k t).move p :=
  over_move p k t .bug [.back t.id t.part] _

theorem failed_move (p : Nat → Nat) (k : Control) (t : Task) : endFailed (k.move p) (t.move p) = (endFailed k t).move p :=
  over_move p k t .failed [] _

theorem backs_move (p : Nat → Nat) (k : Control) (t : Task) : (k.move p).backs (t.move p) = (k.backs t).map (·.move p) := by
  have root : (k.move p).tasks.filter (fun x => decide (x.root = t.root))
      = (k.tasks.filter fun x => decide (x.root = t.root)).map (·.move p) := filter_move (fun _ => rfl) _
  unfold Control.backs
  rw [show (t.move p).root = t.root from rfl, root]
  simp only [List.map_cons, List.map_map]
  rfl

theorem undone_move (p : Nat → Nat) (k : Control) (t : Task) : endUndone (k.move p) (t.move p) = (endUndone k t).move p := by
  unfold endUndone
  rw [backs_move]
  exact over_move p k t .undone (k.backs t) _

theorem done_move (p : Nat → Nat) (k : Control) (t : Task) (v : Val) :
    endDone (k.move p) (t.move p) (v.move p) = (endDone k t v).move p := by
  unfold endDone
  rw [move_shown, ← over_move, show (k.move p).brings (t.move p) = k.brings t from rfl, show (t.move p).scopes = t.scopes from rfl]
  congr 1
  split
  · split <;> rfl
  · rfl

theorem end_move (p : Nat → Nat) (k : Control) (t : Task) : endStopped (k.move p) (t.move p) = (endStopped k t).move p := by
  have := stop_move p { k with running := none } (q := fun x => decide (x.root = t.root)) (fun _ => rfl)
  unfold endStopped
  simp only [show ({ k.move p with running := none } : Control) = ({ k with running := none } : Control).move p from rfl,
    show (t.move p).root = t.root from rfl, this]
  unfold Plan.move
  congr 1
  unfold Control.move
  simp only [List.map_map]
  congr 1
  exact List.map_congr_left fun x _ => free_move p _ .bug x

theorem canWait_move (p : Nat → Nat) (k : Control) (t : Task) : (k.move p).canWait (t.move p) = k.canWait t := by
  unfold Control.canWait
  have (o : Nat) : (k.move p).tasks.any (fun x => decide (x.id = o)) = k.tasks.any (fun x => decide (x.id = o)) :=
    any_move (fun _ => rfl) _
  simp only [this]
  rfl

theorem pause_move (p : Nat → Nat) (k : Control) (t : Task) (outs : List Out) :
    pause (k.move p) (t.move p) outs = (pause k t outs).move p := by
  unfold pause
  rw [canWait_move]
  split
  · simp [Plan.move, Control.move, Task.move]
  · exact end_move p k t

theorem split_move (p : Nat → Nat) (t : Task) (id place : Nat) (parts : List (Nat × Val)) :
    (t.move p).split id place (parts.map fun x => (x.1, x.2.move p)) = (t.split id place parts).map (·.move p) := by
  induction parts generalizing id place with
  | nil => rfl
  | cons x rest ih =>
    simp only [List.map_cons, Task.split, ih]
    simp [Task.move, Job.move, Wait.move, Answer.move, newRegs, Val.move]

theorem resume_move (p : Nat → Nat) (k : Control) (t : Task) (a : Answer) :
    resume (k.move p) (t.move p) (a.move p) = (resume k t a).move p := by
  cases a with
  | ok v =>
    simp only [resume, Answer.move, Plan.move, Control.move, Option.map_some, List.map_nil]
    congr 3
    simp only [Task.move, set_move]
  | failed =>
    simp only [resume, Answer.move]
    show (if t.undo then _ else _) = _
    split
    · exact undone_move p k t
    · simp only [Plan.move, Control.move, Option.map_some, List.map_nil]
      congr 3
      simp only [Task.move]
      congr 1
      exact set_move p _ _ (.num 0)
  | undone => exact undone_move p k t
  | bug => exact bug_move p k t

theorem shut_move (p : Nat → Nat) (k : Control) (which : Scope → Bool) : (k.move p).shut which = (k.shut which).move p := by
  unfold Control.shut
  rw [show (k.move p).closing which = (k.closing which).move p from rfl, stop_move p (k.closing which) (fun _ => rfl)]
  rfl

theorem firsts_move (p : Nat → Nat) {ops : List Op} (h : ∀ op ∈ ops, ∃ scope name n, op = .first scope name n) :
    ops.map (·.move p) = ops := by
  refine (List.map_congr_left fun op hop => ?_).trans (List.map_id _)
  obtain ⟨scope, name, n, rfl⟩ := h op hop
  rfl

/-- What a new scope starts with -/
theorem news_first {code : List (Nat × Module)} {which : Nat → Nat → Bool} {scope kind : Nat} :
    ∀ op ∈ code.flatMap (fun c => c.2.first which scope kind), ∃ scope name n, op = .first scope name n := by
  intro op hop
  obtain ⟨c, _, hop⟩ := List.mem_flatMap.mp hop
  exact ⟨_, first_ops _ _ _ _ op hop⟩

theorem loads_first {scopes : List Scope} {new : Module} {which : Nat → Nat → Bool} :
    ∀ op ∈ scopes.flatMap (fun s => new.first which s.num s.kind), ∃ scope name n, op = .first scope name n := by
  intro op hop
  obtain ⟨c, _, hop⟩ := List.mem_flatMap.mp hop
  exact ⟨_, first_ops _ _ _ _ op hop⟩

theorem openScope_move (p : Nat → Nat) (k : Control) (chain : List Nat) (kind key : Nat) :
    (k.move p).openScope chain kind key = (k.openScope chain kind key).move p := by
  unfold Control.openScope
  rw [shut_move]
  show (if !chain.all k.isLive || chain.isEmpty then _ else
    if k.scopes.any fun s => s.live && s.isIn chain kind && s.key = key then _ else _) = _
  split
  · rfl
  · split
    · rfl
    · simp only [Plan.move, List.map_append, firsts_move p news_first]
      rfl

theorem tidy_move (p : Nat → Nat) (x : Plan) : (x.move p).tidy = x.tidy.move p := by
  have hr : (x.move p).control.running.isSome = x.control.running.isSome := by simp [Plan.move, Control.move]
  have ht : (x.move p).control.tidy = x.control.tidy.move p := by
    unfold Control.tidy Plan.move Control.move
    simp only [any_move (q := fun t => decide (t.ver = _)) (fun _ => rfl)]
  have hd : (x.control.tidy.move p).declared = x.control.tidy.declared := rfl
  unfold Plan.tidy
  rw [hr, ht, hd]
  split
  · rfl
  · simp [Plan.move, Op.move]

/-! ## Below a number

What the second engine holds has only rows that it made. -/

theorem all_below {k : Control} : k.below n = true ↔ ∀ t ∈ k.running.toList ++ k.tasks, t.below n = true := by
  cases h : k.running <;> simp [Control.below, h, and_comm]

theorem Val.below_mono (h : Val.below n v = true) (hn : n ≤ n') : v.below n' = true := by
  cases v <;> simp only [Val.below, decide_eq_true_eq] at *
  omega

theorem Cell.below_mono (h : Cell.below n c = true) (hn : n ≤ n') : c.below n' = true := by
  cases c <;> simp only [Cell.below, decide_eq_true_eq] at *
  omega

theorem task_below {t : Task} : t.below n = true ↔ t.job.below n = true ∧ (∀ v ∈ t.regs, v.below n = true) ∧ t.wait.below n = true := by
  simp [Task.below, and_assoc]

theorem Task.below_mono {t : Task} (h : t.below n = true) (hn : n ≤ n') : t.below n' = true := by
  rw [task_below] at *
  refine ⟨?_, fun v hv => Val.below_mono (h.2.1 v hv) hn, ?_⟩
  · have := h.1
    cases hj : t.job <;> simp only [hj, Job.below] at *
    exact Val.below_mono this hn
  · have := h.2.2
    cases hw : t.wait with
    | got a => cases a <;> simp only [hw, Wait.below, Answer.below] at *; exact Val.below_mono this hn
    | _ => rfl

theorem Control.below_mono {k : Control} (h : k.below n = true) (hn : n ≤ n') : k.below n' = true := by
  rw [all_below] at *
  exact fun t ht => Task.below_mono (h t ht) hn

def Op.below (n : Nat) : Op → Bool
  | .write _ _ c v => c.below n && v.below n
  | _ => true

/-- A plan that only needs rows below `n` -/
structure Plan.Below (x : Plan) (n : Nat) : Prop where
  control : x.control.below n = true
  ops : ∀ op ∈ x.ops, op.below n = true

theorem reg_below {t : Task} (h : t.below n = true) (a : Nat) : (t.regs.getD a (.num 0)).below n = true := by
  rw [List.getD_eq_getElem?_getD]
  cases hr : t.regs[a]? with
  | none => rfl
  | some v => exact (task_below.mp h).2.1 v (List.mem_of_getElem? hr)

theorem free_below {t : Task} {a : Answer} (h : t.below n = true) (ha : a.below n = true) (over : List Nat) :
    (t.free over a).below n = true := by
  have hs := task_below.mp h
  unfold Task.free
  split
  · split
    · exact task_below.mpr ⟨hs.1, hs.2.1, ha⟩
    · exact h
  · split
    · exact task_below.mpr ⟨hs.1, hs.2.1, rfl⟩
    · exact h
  · exact h

theorem set_below {t : Task} (ht : t.below n = true) {v : Val} (hv : v.below n = true) (r : Nat) :
    ∀ x ∈ t.regs.set r v, x.below n = true := by
  intro x hx
  rcases List.mem_or_eq_of_mem_set hx with hx | rfl
  · exact (task_below.mp ht).2.1 x hx
  · exact hv

theorem hears_below {t : Task} {a : Answer} (h : t.below n = true) (ha : a.below n = true) (o place : Nat) (left : Bool) :
    (t.hears o place left a).below n = true := by
  have hs := task_below.mp h
  unfold Task.hears
  split
  · split
    · refine task_below.mpr ⟨hs.1, set_below h ha _, ?_⟩
      cases left
      · rfl
      · exact hs.2.2
    · exact task_below.mpr ⟨hs.1, hs.2.1, ha⟩
  · exact h

theorem over_below {k : Control} {a : Answer} (h : k.below n = true) (ha : a.below n = true) (t : Task) {ops : List Op}
    (ho : ∀ op ∈ ops, op.below n = true) (out : Out) : (k.over t a ops out).Below n := by
  have hk := all_below.mp h
  unfold Control.over
  split
  · constructor
    · rw [all_below]
      intro x hx
      obtain ⟨y, hy, rfl⟩ := List.mem_map.mp (show x ∈ List.map _ _ from hx)
      exact hears_below (hk y (List.mem_append.mpr (.inr (List.mem_filter.mp hy).1))) ha _ _ _
    · intro op hop
      rcases List.mem_append.mp hop with hop | hop
      · exact ho op hop
      · obtain ⟨y, _, rfl⟩ := List.mem_map.mp hop
        rfl
  · constructor
    · rw [all_below]
      intro x hx
      obtain ⟨y, hy, rfl⟩ := List.mem_map.mp (show x ∈ List.map _ _ from hx)
      refine free_below (hk y (List.mem_append.mpr (.inr hy))) ?_ _
      cases a <;> exact ha
    · intro op hop
      rcases List.mem_append.mp hop with hop | hop
      · exact ho op hop
      · simp only [List.mem_singleton] at hop
        exact hop ▸ rfl

theorem stop_below {k : Control} (h : k.below n = true) (which : Task → Bool) : (k.stop which).Below n := by
  constructor
  · rw [all_below] at *
    intro x hx
    rcases List.mem_append.mp hx with hx | hx
    · exact h x (List.mem_append.mpr (.inl hx))
    · obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
      exact free_below (h y (List.mem_append.mpr (.inr (List.mem_filter.mp hy).1))) rfl _
  · intro op hop
    obtain ⟨x, _, rfl⟩ := List.mem_map.mp hop
    rfl

theorem bug_below {k : Control} (h : k.below n = true) (t : Task) : (endBug k t).Below n :=
  over_below h rfl t (by simp [Op.below]) _

theorem stopped_below {k : Control} (h : k.below n = true) (t : Task) : (endStopped k t).Below n := by
  have hk : ({ k with running := none } : Control).below n = true := by
    rw [all_below] at *
    exact fun x hx => h x (List.mem_append.mpr (.inr (by simpa using hx)))
  have hs := stop_below hk (·.root = t.root)
  constructor
  · have := hs.control
    rw [all_below] at *
    intro x hx
    obtain ⟨y, hy, rfl⟩ := List.mem_map.mp (show x ∈ List.map _ _ from hx)
    exact free_below (this y (List.mem_append.mpr (.inr hy))) rfl _
  · intro op hop
    rcases List.mem_cons.mp hop with rfl | hop
    · rfl
    · exact hs.ops op hop

theorem run_below {k : Control} (h : k.below n = true) {t : Task} (ht : t.below n = true) :
    ({ k with running := some t } : Control).below n = true := by
  rw [all_below] at *
  intro x hx
  rcases List.mem_cons.mp (show x ∈ t :: k.tasks from hx) with rfl | hx
  · exact ht
  · exact h x (List.mem_append.mpr (.inr hx))

theorem backs_below (k : Control) (t : Task) : ∀ op ∈ k.backs t, op.below n = true := by
  intro op hop
  obtain ⟨_, _, rfl⟩ := List.mem_map.mp hop
  rfl

theorem backs_noMake (k : Control) (t : Task) : .make ∉ k.backs t := by
  intro hop
  obtain ⟨_, _, hop⟩ := List.mem_map.mp hop
  cases hop

theorem resume_below {k : Control} (h : k.below n = true) {t : Task} (ht : t.below n = true) {a : Answer}
    (ha : a.below n = true) : (resume k t a).Below n := by
  have hs := task_below.mp ht
  cases a with
  | ok v => exact ⟨run_below h (task_below.mpr ⟨hs.1, set_below ht ha _, hs.2.2⟩), by simp [resume]⟩
  | failed =>
    simp only [resume]
    split
    · exact over_below h rfl t (backs_below k t) _
    · exact ⟨run_below h (task_below.mpr ⟨hs.1, set_below ht rfl _, hs.2.2⟩), by simp⟩
  | undone => exact over_below h rfl t (backs_below k t) _
  | bug => exact bug_below h t

theorem pause_below {k : Control} (h : k.below n = true) {t : Task} (ht : t.below n = true) (outs : List Out) :
    (pause k t outs).Below n := by
  unfold pause
  split
  · refine ⟨?_, by simp⟩
    rw [all_below] at *
    intro x hx
    rcases List.mem_append.mp (show x ∈ k.tasks ++ [_] from hx) with hx | hx
    · exact h x (List.mem_append.mpr (.inr hx))
    · simp only [List.mem_singleton] at hx
      exact hx ▸ ht
  · exact stopped_below h t

theorem shut_below {k : Control} (h : k.below n = true) (which : Scope → Bool) : (k.shut which).Below n :=
  have := stop_below (k := k.closing which) h fun t => !t.scopes.all (k.closing which).isLive
  ⟨this.control, this.ops⟩

theorem open_below {k : Control} (h : k.below n = true) (chain : List Nat) (kind key : Nat) :
    (k.openScope chain kind key).Below n := by
  unfold Control.openScope
  split
  · exact ⟨h, by simp⟩
  · split
    · exact ⟨h, by simp⟩
    · have := shut_below h (·.isIn chain kind)
      refine ⟨this.control, fun op hop => ?_⟩
      rcases List.mem_append.mp hop with hop | hop
      · exact this.ops op hop
      · obtain ⟨_, _, _, rfl⟩ := news_first op hop
        rfl

theorem tidy_below {x : Plan} (h : x.Below n) : x.tidy.Below n := by
  unfold Plan.tidy
  split
  · exact h
  · refine ⟨h.control, fun op hop => ?_⟩
    rcases List.mem_append.mp hop with hop | hop
    · exact h.ops op hop
    · simp only [List.mem_singleton] at hop
      exact hop ▸ rfl

theorem start_below {k : Control} (h : k.below n = true) (scope fn : Nat) (job : Job) (hj : job.below n = true) :
    (k.start scope fn job (.num i)).Below n := by
  unfold Control.start
  split
  · split
    · refine ⟨run_below (k := { k with next := k.next + 1 }) h (task_below.mpr ⟨hj, ?_, rfl⟩), by simp⟩
      intro v hv
      simp only [newRegs, List.mem_cons, List.mem_replicate] at hv
      rcases hv with rfl | ⟨_, rfl⟩ <;> rfl
    · exact ⟨h, by simp⟩
  · exact ⟨h, by simp⟩

theorem load_below {k : Control} (h : k.below n = true) (new : Module) (now : Bool) : (k.load new now).Below n := by
  unfold Control.load
  simp only
  split
  · exact ⟨h, by simp⟩
  · have := stop_below h (k.inWay new)
    refine ⟨this.control, fun op hop => ?_⟩
    rcases List.mem_append.mp hop with hop | hop
    · exact this.ops op hop
    · rcases List.mem_cons.mp hop with rfl | hop
      · rfl
      · obtain ⟨_, _, _, rfl⟩ := loads_first op hop
        rfl

/-! ## The two engines -/

/-- Memory in the first engine and in the second, which also cleans up. -/
structure MemAlike (p : Nat → Nat) (m m' : Mem) : Prop where
  inj : Inj p
  old : ∀ r < m'.rows, p r < m.rows
  notes : m.notes = m'.notes.map (·.move p)
  cells : ∀ c, c.below m'.rows = true → look (c.move p) m.cells = (look c m'.cells).move p
  notesBelow : ∀ n ∈ m'.notes, n.below m'.rows = true
  cellsBelow : ∀ c, (look c m'.cells).below m'.rows = true
  free : ∀ r name, m.rows ≤ r → look (.field r name) m.cells = .num 0
  free' : ∀ r name, m'.rows ≤ r → look (.field r name) m'.cells = .num 0

/-- They take the same steps, and differ in the numbers of rows only. -/
structure Alike (p : Nat → Nat) (e f : Engine) : Prop where
  mem : MemAlike p e.mem f.mem
  /-- The next new record gets this row in the one and that row in the other. -/
  next : p f.mem.rows = e.mem.rows
  control : e.control = f.control.move p
  below : f.control.below f.mem.rows = true

theorem Val.move_same (h : ∀ r < n, p r = q r) {v : Val} (hv : v.below n = true) : v.move p = v.move q := by
  cases v with
  | num => rfl
  | row r => simp only [Val.below, decide_eq_true_eq] at hv; simp [Val.move, h r hv]

theorem Cell.move_same (h : ∀ r < n, p r = q r) {c : Cell} (hc : c.below n = true) : c.move p = c.move q := by
  cases c with
  | slot => rfl
  | field r => simp only [Cell.below, decide_eq_true_eq] at hc; simp [Cell.move, h r hc]

theorem Note.move_same (h : ∀ r < n, p r = q r) {x : Note} (hx : x.below n = true) : x.move p = x.move q := by
  simp only [Note.below, Bool.and_eq_true] at hx
  simp only [Note.move, Cell.move_same h hx.1, Val.move_same h hx.2]

theorem Task.move_same (h : ∀ r < n, p r = q r) {t : Task} (ht : t.below n = true) : t.move p = t.move q := by
  have hs := task_below.mp ht
  have hr : t.regs.map (·.move p) = t.regs.map (·.move q) := List.map_congr_left fun v hv => Val.move_same h (hs.2.1 v hv)
  have hj : t.job.move p = t.job.move q := by
    have := hs.1
    cases hj : t.job <;> simp only [hj, Job.below, Job.move] at *
    rw [Val.move_same h this]
  have hw : t.wait.move p = t.wait.move q := by
    have := hs.2.2
    cases hw : t.wait with
    | got a => cases a <;> simp only [hw, Wait.below, Answer.below, Wait.move, Answer.move] at *; rw [Val.move_same h this]
    | _ => rfl
  simp only [Task.move, hr, hj, hw]

theorem Control.move_same (h : ∀ r < n, p r = q r) {k : Control} (hk : k.below n = true) : k.move p = k.move q := by
  rw [all_below] at hk
  unfold Control.move
  congr 1
  · exact List.map_congr_left fun t ht => Task.move_same h (hk t (List.mem_append.mpr (.inr ht)))
  · cases hr : k.running with
    | none => rfl
    | some t => simp only [Option.map_some]; rw [Task.move_same h (hk t (by simp [hr]))]

/-- The next new row can always be given the same number again, because nothing below changes. -/
theorem MemAlike.again (h : MemAlike p m m') (hk : k = Control.move p k') (hb : k'.below m'.rows = true) :
    ∃ q, Alike q ⟨k, m⟩ ⟨k', m'⟩ := by
  let q := fun r => places (p m'.rows) m.rows (p r)
  have same : ∀ r < m'.rows, p r = q r := by
    intro r hr
    have h1 := h.old r hr
    have h2 : p r ≠ p m'.rows := fun he => Nat.lt_irrefl _ (h.inj _ _ he ▸ hr)
    simp only [q, places, h2, ite_false]
    rw [ite_eq_right (Nat.ne_of_lt h1)]
  have inj : Inj q := fun a b he => by
    have := congrArg (places (p m'.rows) m.rows) he
    simp only [q, places_twice] at this
    exact h.inj _ _ this
  refine ⟨q, { h with inj, old := ?_, notes := ?_, cells := ?_ }, ?_, ?_, hb⟩
  · intro r hr
    rw [← same r hr]
    exact h.old r hr
  · rw [h.notes]
    exact List.map_congr_left fun n hn => Note.move_same same (h.notesBelow n hn)
  · intro c hc
    rw [← Cell.move_same same hc, h.cells c hc]
    exact Val.move_same same (h.cellsBelow c)
  · simp [q, places]
  · rw [hk]
    exact Control.move_same same hb

/-! ## Memory -/

theorem under_move (h : Inj p) {q : Note → Bool} (hq : ∀ n, q (Note.move p n) = q n) (c : Cell) (v : Val) (notes : List Note) :
    under q (c.move p) (v.move p) (notes.map (·.move p)) = (under q c v notes).move p := by
  induction notes generalizing v with
  | nil => rfl
  | cons n rest ih =>
    simp only [List.map_cons, under, hq]
    by_cases hc : n.cell = c
    · have any : (rest.map (·.move p)).any (fun x => q x && x.cell = c.move p) = rest.any fun x => q x && x.cell = c := by
        rw [List.any_map]
        congr 1
        funext x
        simp only [Function.comp, hq, show (x.move p).cell = x.cell.move p from rfl, h.cell]
      rw [ite_eq_left (show (n.move p).cell = c.move p from h.cell.mpr hc), ite_eq_left hc]
      split
      · exact ih n.old
      · simp only [show (n.move p).more = n.more from rfl, any]
        cases n.more with
        | none => rfl
        | some d =>
          simp only
          split
          · rw [← Val.plus_move]
            exact congrArg (·.plus d) (ih n.old)
          · rfl
    · rw [ite_eq_right (show ¬(n.move p).cell = c.move p from fun he => hc (h.cell.mp he)), ite_eq_right hc]
      exact ih v

theorem relink_move (h : Inj p) {q : Note → Bool} (hq : ∀ n, q (Note.move p n) = q n) (notes : List Note) :
    relink q (notes.map (·.move p)) = (relink q notes).map (·.move p) := by
  induction notes with
  | nil => rfl
  | cons n rest ih =>
    simp only [List.map_cons, relink, hq]
    split
    · exact ih
    · rw [List.map_cons, ih]
      congr 1
      simp only [Note.move]
      congr 1
      exact under_move h hq n.cell n.old rest

theorem settle_move (h : Inj p) (task : Nat) (final : List Cell) (notes : List Note) :
    settle task (final.map (·.move p)) (notes.map (·.move p)) = (settle task final notes).map (·.move p) := by
  induction notes generalizing final with
  | nil => rfl
  | cons n rest ih =>
    have : (n.move p).cell ∈ final.map (·.move p) ↔ n.cell ∈ final := by
      constructor
      · intro hm
        obtain ⟨c, hc, he⟩ := List.mem_map.mp hm
        exact h.cell.mp he ▸ hc
      · exact fun hm => List.mem_map_of_mem hm
    simp only [List.map_cons, settle, this, show (n.move p).task = n.task from rfl, show (n.move p).more = n.more from rfl]
    split
    · exact ih final
    · split
      · split
        · exact ih (n.cell :: final)
        · rw [ih, List.map_cons]; rfl
      · rw [ih, List.map_cons]

theorem sift_move (h : Inj p) (notes : List Note) : sift (notes.map (·.move p)) = (sift notes).map (·.move p) := by
  induction notes with
  | nil => rfl
  | cons n rest ih =>
    have any : ((sift rest).map (·.move p)).any (·.cell = (n.move p).cell) = (sift rest).any (·.cell = n.cell) := by
      rw [List.any_map]
      congr 1
      funext x
      simp only [Function.comp, Note.move, h.cell]
    simp only [List.map_cons, sift, ih, any, show (n.move p).final = n.final from rfl]
    split <;> rfl

theorem again_move (h : Inj p) (c : Cell) (w : What) (notes : List Note) :
    again (c.move p) (w.move p) (notes.map (·.move p)) = (again c w notes).map (·.move p) := by
  induction notes with
  | nil => rfl
  | cons n rest ih =>
    simp only [List.map_cons, again, show (n.move p).cell = n.cell.move p from rfl, h.cell]
    split
    · simp only [What.move_more, List.map_cons, Note.move]
    · rw [ih, List.map_cons]

theorem Val.plus_below (v : Val) (d : Int) : (v.plus d).below n = v.below n := by cases v <;> rfl

theorem What.on_below {w : What} (hw : w.below n = true) (hv : Val.below n v = true) : (w.on v).below n = true := by
  cases w with
  | set => exact hw
  | add d => exact (Val.plus_below v d).trans hv

theorem under_below {q : Note → Bool} {notes : List Note} (h : ∀ x ∈ notes, x.below n = true) (hv : Val.below n v = true) :
    (under q c v notes).below n = true := by
  induction notes generalizing v with
  | nil => exact hv
  | cons x rest ih =>
    have hx := h x (by simp)
    simp only [Note.below, Bool.and_eq_true] at hx
    have ih {v} := ih (v := v) fun y hy => h y (by simp [hy])
    unfold under
    split
    · split
      · exact ih hx.2
      · split
        · exact hv
        · split
          · rw [Val.plus_below]; exact ih hx.2
          · exact hv
    · exact ih hv

theorem relink_below {q : Note → Bool} {notes : List Note} (h : ∀ x ∈ notes, x.below n = true) :
    ∀ x ∈ relink q notes, x.below n = true := by
  induction notes with
  | nil => simp [relink]
  | cons x rest ih =>
    have ih := ih fun y hy => h y (by simp [hy])
    unfold relink
    split
    · exact ih
    · intro y hy
      rcases List.mem_cons.mp hy with rfl | hy
      · have hx := h x (by simp)
        simp only [Note.below, Bool.and_eq_true] at hx ⊢
        exact ⟨hx.1, under_below (fun y hy => h y (by simp [hy])) hx.2⟩
      · exact ih y hy

theorem noted_move (h : Inj p) (notes : List Note) (c : Cell) (task part : Nat) :
    ((notes.map (·.move p)).find? (·.cell = c.move p)).any (·.isOf task part)
      = (notes.find? (·.cell = c)).any (·.isOf task part) := by
  rw [List.find?_map]
  have : ((fun x : Note => decide (x.cell = c.move p)) ∘ fun x : Note => x.move p) = fun x : Note => decide (x.cell = c) := by
    funext x
    simp only [Function.comp, Note.move, h.cell]
  rw [this]
  cases notes.find? (·.cell = c) <;> rfl

/-- Every operation but a new record keeps the two alike. -/
theorem act_alike (h : MemAlike p m m') (op : Op) (hb : op.below m'.rows = true) (hm : op ≠ .make) :
    MemAlike p (m.act (op.move p)) (m'.act op) ∧ (m.act (op.move p)).rows = m.rows ∧ (m'.act op).rows = m'.rows := by
  have rows (m : Mem) (op : Op) (hm : op ≠ .make) : (m.act op).rows = m.rows := by
    cases op with
    | make => exact absurd rfl hm
    | first => simp only [Mem.act]; split <;> rfl
    | _ => rfl
  refine ⟨?_, rows _ _ (by cases op <;> simp [Op.move] at hm ⊢), rows _ _ hm⟩
  cases op with
  | make => exact absurd rfl hm
  | write task part c v =>
    simp only [Op.below, Bool.and_eq_true] at hb
    have cellNew (r name) (hr : m.rows ≤ r) : c.move p ≠ .field r name := by
      intro he
      cases c with
      | slot => cases he
      | field x y =>
        have hx := hb.1
        simp only [Cell.below, decide_eq_true_eq] at hx
        simp only [Cell.move] at he
        injection he with he
        have := h.old x hx
        omega
    have cellNew' (r name) (hr : m'.rows ≤ r) : c ≠ .field r name := by
      rintro rfl
      have hx := hb.1
      simp only [Cell.below, decide_eq_true_eq] at hx
      omega
    refine { h with notes := ?_, cells := ?_, notesBelow := ?_, cellsBelow := ?_, free := ?_, free' := ?_ }
    · simp only [Op.move, Mem.act, Mem.write, h.notes, noted_move h.inj]
      split
      · exact again_move h.inj c v _
      · simp only [List.map_cons, Note.move, h.cells c hb.1, What.move_more]
    · intro d hd
      simp only [Op.move, Mem.act, Mem.write, look_put, h.inj.cell]
      split
      · rw [h.cells c hb.1, What.on_move]
      · exact h.cells d hd
    · intro n hn
      simp only [Mem.act, Mem.write] at hn
      split at hn
      · obtain ⟨x, hx, _, hc, ho⟩ := again_mem hn
        have := h.notesBelow x hx
        unfold Note.below at this ⊢
        rwa [hc, ho] at this
      · rcases List.mem_cons.mp hn with rfl | hn
        · simp only [Note.below, Bool.and_eq_true]
          exact ⟨hb.1, h.cellsBelow c⟩
        · exact h.notesBelow n hn
    · intro d
      simp only [Mem.act, Mem.write, look_put]
      split
      · exact What.on_below hb.2 (h.cellsBelow c)
      · exact h.cellsBelow d
    · intro r name hr
      simp only [Op.move, Mem.act, Mem.write, look_put, cellNew r name hr, ite_false]
      exact h.free r name hr
    · intro r name hr
      simp only [Mem.act, Mem.write, look_put, cellNew' r name hr, ite_false]
      exact h.free' r name hr
  | back task part =>
    have hq (n : Note) : (fun n : Note => !n.final && decide (n.task = task) && decide (part ≤ n.part)) (n.move p)
        = (fun n : Note => !n.final && decide (n.task = task) && decide (part ≤ n.part)) n := rfl
    refine { h with notes := ?_, cells := ?_, notesBelow := ?_, cellsBelow := ?_, free := ?_, free' := ?_ }
    · simp only [Op.move, Mem.act, Mem.back, h.notes]
      exact (congrArg sift (relink_move h.inj hq _)).trans (sift_move h.inj _)
    · intro c hc
      simp only [Op.move, Mem.act, look_back, h.notes, h.cells c hc]
      exact under_move h.inj hq _ _ _
    · exact fun n hn => relink_below h.notesBelow n (sift_mem hn)
    · intro c
      simp only [Mem.act, look_back]
      exact under_below h.notesBelow (h.cellsBelow c)
    · intro r name (hr : m.rows ≤ r)
      simp only [Op.move, Mem.act, look_back, h.free r name hr]
      refine under_not fun n hn _ hc => ?_
      rw [h.notes] at hn
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hn
      have hx := h.notesBelow x hx
      simp only [Note.below, Bool.and_eq_true] at hx
      cases hcell : x.cell with
      | slot => simp [Note.move, Cell.move, hcell] at hc
      | field y z =>
        simp only [Note.move, Cell.move, hcell] at hc
        injection hc with hc
        have h1 := hx.1
        simp only [hcell, Cell.below, decide_eq_true_eq] at h1
        have := h.old y h1
        omega
    · intro r name (hr : m'.rows ≤ r)
      simp only [Mem.act, look_back, h.free' r name hr]
      refine under_not fun n hn _ hc => ?_
      have hx := h.notesBelow n hn
      simp only [Note.below, Bool.and_eq_true, hc, Cell.below, decide_eq_true_eq] at hx
      have := hx.1
      omega
  | settle task =>
    exact { h with
      notes := by simp only [Op.move, Mem.act, h.notes]; exact (congrArg sift (settle_move h.inj task [] _)).trans (sift_move h.inj _)
      notesBelow := fun n hn => by
        obtain ⟨x, hx, _, hc, ho⟩ := settle_mem (sift_mem hn)
        have := h.notesBelow x hx
        unfold Note.below at this ⊢
        rwa [hc, ho] at this }
  | give task to part =>
    have cell (n : Note) : (n.give task to part).cell = n.cell := by unfold Note.give; split <;> rfl
    have old (n : Note) : (n.give task to part).old = n.old := by unfold Note.give; split <;> rfl
    have same (q : Nat → Nat) (n : Note) : (n.move q).give task to part = (n.give task to part).move q := by
      unfold Note.give
      show (if (!n.final && decide (n.task = task)) = true then _ else _) = _
      split <;> rfl
    refine { h with notes := ?_, notesBelow := ?_ }
    · simp only [Op.move, Mem.act, h.notes, List.map_map]
      exact List.map_congr_left fun n _ => same p n
    · intro n hn
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hn
      have := h.notesBelow x hx
      show (x.give task to part).below m'.rows = true
      unfold Note.below
      rw [cell, old]
      exact this
  | keep q =>
    have kept (c : Cell) : (c.move p).kept q = c.kept q := by cases c <;> rfl
    refine { h with notes := ?_, cells := ?_, notesBelow := ?_, cellsBelow := ?_, free := ?_, free' := ?_ }
    · simp only [Op.move, Mem.act, h.notes, List.filter_map]
      congr 2
      funext n
      exact kept n.cell
    · intro c hc
      simp only [Op.move, Mem.act, look_filter, kept]
      split
      · exact h.cells c hc
      · rfl
    · exact fun n hn => h.notesBelow n (List.mem_filter.mp hn).1
    · intro c
      simp only [Mem.act, look_filter]
      split
      · exact h.cellsBelow c
      · rfl
    · intro r name hr
      simp only [Op.move, Mem.act, look_filter, h.free r name hr, ite_self]
    · intro r name hr
      simp only [Mem.act, look_filter, h.free' r name hr, ite_self]
  | first scope name n =>
    have slot (c : Cell) : c.move p = .slot scope name ↔ c = .slot scope name := by
      cases c <;> simp [Cell.move]
    have any : m.notes.any (·.cell = .slot scope name) = m'.notes.any (·.cell = .slot scope name) := by
      rw [h.notes, List.any_map]
      congr 1
      funext x
      simp only [Function.comp, Note.move, slot]
    simp only [Op.move, Mem.act, any]
    split
    · exact h
    · refine { h with cells := ?_, cellsBelow := ?_, free := ?_, free' := ?_ }
      · intro c hc
        have (d : Cell) : Cell.slot scope name = d.move p ↔ Cell.slot scope name = d := by
          rw [eq_comm, slot, eq_comm]
        simp only [look_put, this]
        split
        · rfl
        · exact h.cells c hc
      · intro c
        simp only [look_put]
        split
        · rfl
        · exact h.cellsBelow c
      · intro r x hr
        simp only [look_put, reduceCtorEq, ite_false]
        exact h.free r x hr
      · intro r x hr
        simp only [look_put, reduceCtorEq, ite_false]
        exact h.free' r x hr

theorem acts_alike (h : MemAlike p m m') (ops : List Op) (hb : ∀ op ∈ ops, op.below m'.rows = true) (hm : .make ∉ ops) :
    MemAlike p ((ops.map (·.move p)).foldl Mem.act m) (ops.foldl Mem.act m') ∧ (ops.foldl Mem.act m').rows = m'.rows := by
  induction ops generalizing m m' with
  | nil => exact ⟨h, rfl⟩
  | cons op ops ih =>
    have h1 := act_alike h op (hb op (by simp)) (fun he => hm (by simp [he]))
    have h2 := ih h1.1 (fun op ho => h1.2.2 ▸ hb op (by simp [ho])) (fun he => hm (by simp [he]))
    exact ⟨h2.1, h2.2.trans h1.2.2⟩

theorem make_alike (h : MemAlike p m m') (next : p m'.rows = m.rows) : MemAlike p (m.act .make) (m'.act .make) := by
  have look_free (c : Cell) (hc : c.below (m'.rows + 1) = true) : look (c.move p) m.cells = (look c m'.cells).move p := by
    by_cases hb : c.below m'.rows = true
    · exact h.cells c hb
    · cases c with
      | slot => exact absurd rfl hb
      | field r name =>
        simp only [Cell.below, decide_eq_true_eq] at hc hb
        have : r = m'.rows := by omega
        subst this
        simp only [Cell.move, next, h.free _ name (Nat.le_refl _), h.free' _ name (Nat.le_refl _), Val.move]
  refine ⟨h.inj, ?_, h.notes, look_free, ?_, ?_, fun r name hr => h.free r name (Nat.le_of_succ_le hr),
    fun r name hr => h.free' r name (Nat.le_of_succ_le hr)⟩
  · intro r (hr : r < m'.rows + 1)
    show p r < m.rows + 1
    by_cases he : r = m'.rows
    · rw [he, next]; exact Nat.lt_succ_self _
    · exact Nat.lt_succ_of_lt (h.old r (by omega))
  · intro n hn
    have := h.notesBelow n hn
    simp only [Note.below, Bool.and_eq_true] at this ⊢
    exact ⟨Cell.below_mono this.1 (Nat.le_succ _), Val.below_mono this.2 (Nat.le_succ _)⟩
  · exact fun c => Val.below_mono (h.cellsBelow c) (Nat.le_succ _)

/-! ## One step -/

/-- What a plan needs for the two engines to stay alike -/
structure Fine (x : Plan) (rows : Nat) : Prop where
  below : x.Below rows
  noMake : .make ∉ x.ops

theorem stop_noMake (k : Control) (q : Task → Bool) : .make ∉ (k.stop q).ops := by
  intro h
  obtain ⟨x, _, hx⟩ := List.mem_map.mp h
  cases hx

theorem over_noMake (k : Control) (t : Task) (a : Answer) {ops : List Op} (h : .make ∉ ops) (out : Out) :
    .make ∉ (k.over t a ops out).ops := by
  unfold Control.over
  split <;> simp [h]

theorem stopped_noMake (k : Control) (t : Task) : .make ∉ (endStopped k t).ops := by
  intro h
  rcases List.mem_cons.mp h with h | h
  · cases h
  · exact stop_noMake _ _ h

theorem pause_noMake (k : Control) (t : Task) (outs : List Out) : .make ∉ (pause k t outs).ops := by
  unfold pause
  split
  · simp
  · exact stopped_noMake k t

theorem tidy_fine {x : Plan} (h : Fine x n) : Fine x.tidy n := by
  refine ⟨tidy_below h.below, ?_⟩
  unfold Plan.tidy
  split
  · exact h.noMake
  · simpa using h.noMake

/-- What a `Single` starts, with rows that changed places -/
theorem called_move (p : Nat → Nat) (k : Control) (name : Nat) (home : List Nat) (v : Val) :
    (k.move p).called name home (v.move p) = ((k.called name home v).1.move p, (k.called name home v).2.move p) := by
  unfold Control.called
  rw [show (k.move p).sources = k.sources from rfl, show (k.move p).keyOf = k.keyOf from rfl]
  split <;> rfl

theorem called_below {v : Val} (h : v.below n = true) (k : Control) (name : Nat) (home : List Nat) :
    (k.called name home v).1.below n = true ∧ (k.called name home v).2.below n = true := by
  unfold Control.called
  split
  · exact ⟨rfl, rfl⟩
  · exact ⟨h, h⟩

/-- A step of the running task, in both engines -/
theorem exec_alike (h : Alike p e f) {k : Control} (hk : k.below f.mem.rows = true) {t : Task}
    (ht : t.below f.mem.rows = true) (i : Ins) :
    exec (k.move p) e.mem (t.move p) i = (exec k f.mem t i).move p ∧
      (Fine (exec k f.mem t i) f.mem.rows ∨
        (exec k f.mem t i).ops = [.make] ∧ (exec k f.mem t i).control.below (f.mem.rows + 1) = true ∧
          (exec k f.mem t i).control.running.isSome) := by
  have hs := task_below.mp ht
  have reg (a : Nat) := reg_move p t.regs a
  have regB (a : Nat) := reg_below ht a
  have bug : endBug (k.move p) (t.move p) = (endBug k t).move p ∧ (Fine (endBug k t) f.mem.rows ∨
      (endBug k t).ops = [.make] ∧ (endBug k t).control.below (f.mem.rows + 1) = true ∧ (endBug k t).control.running.isSome) :=
    ⟨bug_move p k t, .inl ⟨bug_below hk t, over_noMake k t .bug (by simp) _⟩⟩
  -- Going on with a new value in a register
  have goes (r : Nat) (v : Val) (hv : v.below f.mem.rows = true) :
      let x : Plan := { control := { k with running := some { t with place := t.place + 1, regs := t.regs.set r v } } }
      ({ control := { k.move p with running := some { t.move p with place := t.place + 1, regs := (t.move p).regs.set r (v.move p) } } } : Plan)
        = x.move p ∧ (Fine x f.mem.rows ∨ x.ops = [.make] ∧ x.control.below (f.mem.rows + 1) = true ∧ x.control.running.isSome) := by
    refine ⟨?_, .inl ⟨⟨run_below hk (task_below.mpr ⟨hs.1, set_below ht hv r, hs.2.2⟩), by simp⟩, by simp⟩⟩
    simp only [Plan.move, Control.move, Option.map_some, List.map_nil, Task.move, set_move]
  -- Going on with a write
  have writes (c : Cell) (v : What) (hc : c.below f.mem.rows = true) (hv : v.below f.mem.rows = true) :
      let x : Plan := ⟨{ k with running := some { t with place := t.place + 1 } }, [.write t.id t.part c v], []⟩
      (⟨{ k.move p with running := some { t.move p with place := t.place + 1 } }, [.write t.id t.part (c.move p) (v.move p)], []⟩ : Plan)
        = x.move p ∧ (Fine x f.mem.rows ∨ x.ops = [.make] ∧ x.control.below (f.mem.rows + 1) = true ∧ x.control.running.isSome) :=
    ⟨rfl, .inl ⟨⟨run_below hk (task_below.mpr hs), by simp [Op.below, hc, hv]⟩, by simp⟩⟩
  have pauses (k : Control) (hk : k.below f.mem.rows = true) (t : Task) (ht : t.below f.mem.rows = true) (outs : List Out) :
      pause (k.move p) (t.move p) outs = (pause k t outs).move p ∧ (Fine (pause k t outs) f.mem.rows ∨
        (pause k t outs).ops = [.make] ∧ (pause k t outs).control.below (f.mem.rows + 1) = true ∧
          (pause k t outs).control.running.isSome) :=
    ⟨pause_move p k t outs, .inl ⟨pause_below hk ht outs, pause_noMake k t outs⟩⟩
  cases i with
  | num r n => exact goes r (.num n) rfl
  | add r a n =>
    simp only [exec, show (t.move p).regs = t.regs.map (·.move p) from rfl, reg]
    cases t.regs.getD a (.num 0) with
    | num x => exact goes r (.num (x + n)) rfl
    | row x => exact bug
  | read r up name =>
    simp only [exec, show (t.move p).scopes = t.scopes from rfl]
    split
    · next s _ =>
      have := h.mem.cells (.slot s name) rfl
      simp only [Cell.move] at this
      rw [this]
      exact goes r _ (h.mem.cellsBelow _)
    · exact bug
  | peek r up kind key name =>
    simp only [exec, show (t.move p).scopes = t.scopes from rfl, show (k.move p).find = k.find from rfl]
    split
    · next s _ =>
      have := h.mem.cells (.slot s.num name) rfl
      simp only [Cell.move] at this
      rw [this]
      exact goes r _ (h.mem.cellsBelow _)
    · exact goes r (.num 0) rfl
  | write up name a =>
    simp only [exec, show (t.move p).scopes = t.scopes from rfl, show (t.move p).regs = t.regs.map (·.move p) from rfl, reg]
    split
    · next s _ => exact writes (.slot s name) (.set _) rfl (regB a)
    · exact bug
  | more up name a =>
    simp only [exec, show (t.move p).scopes = t.scopes from rfl, show (t.move p).regs = t.regs.map (·.move p) from rfl, reg]
    split
    · next s _ =>
      have := h.mem.cells (.slot s name) rfl
      simp only [Cell.move] at this
      rw [this]
      cases look (.slot s name) f.mem.cells with
      | row => exact bug
      | num x =>
        cases t.regs.getD a (.num 0) with
        | row => exact bug
        | num d => exact writes (.slot s name) (.add d) rfl rfl
    · exact bug
  | make r =>
    constructor
    · simp only [exec, Plan.move, Control.move, Option.map_some, List.map_cons, List.map_nil, Op.move, Task.move, ← h.next]
      congr 3
      rw [← set_move]
      rfl
    · refine .inr ⟨rfl, run_below (Control.below_mono hk (Nat.le_succ _)) (task_below.mpr ?_), rfl⟩
      have hs := task_below.mp (Task.below_mono ht (Nat.le_succ _))
      exact ⟨hs.1, set_below (Task.below_mono ht (Nat.le_succ _)) (by simp [Val.below]) r, hs.2.2⟩
  | get r a name =>
    simp only [exec, show (t.move p).regs = t.regs.map (·.move p) from rfl, reg]
    have hb := regB a
    cases ha : t.regs.getD a (.num 0) with
    | num x => exact bug
    | row x =>
      rw [ha] at hb
      have := h.mem.cells (.field x name) (by simpa [Val.below, Cell.below] using hb)
      simp only [Cell.move] at this
      simp only [Val.move, this]
      exact goes r _ (h.mem.cellsBelow _)
  | set a name r =>
    simp only [exec, show (t.move p).regs = t.regs.map (·.move p) from rfl, reg]
    have hb := regB a
    cases ha : t.regs.getD a (.num 0) with
    | num x => exact bug
    | row x =>
      rw [ha] at hb
      exact writes (.field x name) (.set _) (by simpa [Val.below, Cell.below] using hb) (regB r)
  | call r effect a undo =>
    simp only [exec, show (t.move p).regs = t.regs.map (·.move p) from rfl, reg, move_shown]
    exact pauses { k with next := k.next + 1 } hk
      { t with place := t.place + 1, wait := .call k.next, into := r, undo := undo } (task_below.mpr ⟨hs.1, hs.2.1, rfl⟩) _
  | single r name up a undo =>
    have called := called_move p k name (t.scopes.drop up) (t.regs.getD a (.num 0))
    have calledB := called_below (regB a) k name (t.scopes.drop up)
    simp only [exec, show (t.move p).regs = t.regs.map (·.move p) from rfl, reg, show (t.move p).scopes = t.scopes from rfl, called]
    generalize k.called name (t.scopes.drop up) (t.regs.getD a (.num 0)) = run at calledB
    obtain ⟨job, input⟩ := run
    simp only at calledB ⊢
    have same (o : Task) : (o.move p).runs (job.move p) (t.scopes.drop up) = o.runs job (t.scopes.drop up) := by
      simp only [Task.runs, show (o.move p).job = o.job.move p from rfl, move_job]
      rfl
    rw [show (t.move p) :: (k.move p).tasks = (t :: k.tasks).map (·.move p) from rfl]
    rw [find_both (p := p) (q := (·.runs (job.move p) (t.scopes.drop up))) (r := (·.runs job (t.scopes.drop up))) same]
    cases (t :: k.tasks).find? _ with
    | some o =>
      have hj : (o.move p).job = job.move p ↔ o.job = job := h.mem.inj.job
      simp only [Option.map_some, hj]
      show (if (decide (o.job = _) && decide (o.ver = t.ver)) = true then _ else _) = _ ∧ _
      by_cases hc : (decide (o.job = job) && decide (o.ver = t.ver)) = true
      · simp only [hc, ite_true]
        exact pauses k hk { t with place := t.place + 1, wait := .run o.id, into := r, undo := undo }
          (task_below.mpr ⟨hs.1, hs.2.1, rfl⟩) _
      · simp only [hc, ite_false, Bool.false_eq_true]
        have := pauses k hk { t with wait := .turn o.id, into := t.regs.length, undo := undo }
          (task_below.mpr ⟨hs.1, hs.2.1, rfl⟩) []
        simpa [Task.move, Wait.move] using this
    | none =>
      simp only [Option.map_none]
      show (if ((t.scopes.drop up).isEmpty || !(t.scopes.drop up).all k.isLive ||
        !(k.code.any fun c => c.1 = t.ver && c.2.funs.any (·.1 = name))) = true then _ else _) = _ ∧ _
      by_cases hc : ((t.scopes.drop up).isEmpty || !(t.scopes.drop up).all k.isLive ||
        !(k.code.any fun c => c.1 = t.ver && c.2.funs.any (·.1 = name))) = true
      · simp only [hc, ite_true]; exact bug
      · simp only [hc, ite_false, Bool.false_eq_true]
        let new : Task :=
          { id := k.next, job, scopes := t.scopes.drop up, ver := t.ver
            fn := name, regs := newRegs input, wait := .got (.ok input) }
        have hnew : new.below f.mem.rows = true := task_below.mpr ⟨calledB.1, by
          intro v hv
          simp only [new, newRegs, List.mem_cons, List.mem_replicate] at hv
          rcases hv with rfl | ⟨_, rfl⟩
          · exact calledB.2
          · rfl, calledB.2⟩
        have hk' : ({ k with next := k.next + 1, tasks := k.tasks ++ [new] } : Control).below f.mem.rows = true := by
          rw [all_below] at hk ⊢
          intro x hx
          simp only [List.mem_append, List.mem_singleton] at hx hk
          rcases hx with hx | hx | hx
          · exact hk x (.inl hx)
          · exact hk x (.inr hx)
          · exact hx ▸ hnew
        have := pauses _ hk' { t with place := t.place + 1, wait := .run k.next, into := r, undo := undo }
          (task_below.mpr ⟨hs.1, hs.2.1, rfl⟩) [.began k.next t.ver]
        simpa [Control.move, Task.move, new, Wait.move, Answer.move, newRegs, Val.move] using this
  | together r parts undo =>
    simp only [exec, show (t.move p).regs = t.regs.map (·.move p) from rfl, reg, canWait_move]
    show (if (parts.isEmpty || !(k.code.any fun c => c.1 = t.ver && parts.all fun x => c.2.funs.any (·.1 = x.1))) = true then _
      else _) = _ ∧ _
    by_cases hc : (parts.isEmpty || !(k.code.any fun c => c.1 = t.ver && parts.all fun x => c.2.funs.any (·.1 = x.1))) = true
    · simp only [hc, ite_true]; exact bug
    · simp only [hc, ite_false, Bool.false_eq_true]
      by_cases hw : (!k.canWait t) = true
      · simp only [hw, ite_true]
        exact ⟨end_move p k t, .inl ⟨stopped_below hk t, stopped_noMake k t⟩⟩
      · simp only [hw, ite_false, Bool.false_eq_true]
        let inputs := parts.map fun x => (x.1, t.regs.getD x.2 (.num 0))
        have hin : ∀ x ∈ inputs, x.2.below f.mem.rows = true := by
          intro x hx
          obtain ⟨y, _, rfl⟩ := List.mem_map.mp hx
          exact regB y.2
        have hnew : ∀ id place, ∀ x ∈ t.split id place inputs, x.below f.mem.rows = true := by
          generalize inputs = l at hin
          induction l with
          | nil => simp [Task.split]
          | cons y rest ih =>
            intro id place x hx
            rcases List.mem_cons.mp hx with rfl | hx
            · refine task_below.mpr ⟨rfl, ?_, hin y (by simp)⟩
              intro v hv
              simp only [newRegs, List.mem_cons, List.mem_replicate] at hv
              rcases hv with rfl | ⟨_, rfl⟩
              · exact hin y (by simp)
              · rfl
            · exact ih (fun z hz => hin z (by simp [hz])) _ _ x hx
        have hk' : ({ k with next := k.next + parts.length, tasks := k.tasks ++ t.split k.next 0 inputs } : Control).below
            f.mem.rows = true := by
          rw [all_below] at hk ⊢
          intro x hx
          simp only [List.mem_append] at hx hk
          rcases hx with hx | hx | hx
          · exact hk x (.inl hx)
          · exact hk x (.inr hx)
          · exact hnew _ _ x hx
        have hs' := split_move p t k.next 0 inputs
        have hm : inputs.map (fun x => (x.1, x.2.move p)) = parts.map fun x => (x.1, (t.regs.getD x.2 (.num 0)).move p) := by
          simp [inputs]
        rw [hm] at hs'
        have := pauses _ hk' { t with place := t.place + 1, wait := .parts, into := r, undo := undo }
          (task_below.mpr ⟨hs.1, hs.2.1, rfl⟩) ((t.split k.next 0 inputs).map fun x => .began x.id t.ver)
        have hout : ((t.split k.next 0 inputs).map (·.move p)).map (fun x => Out.began x.id t.ver)
            = (t.split k.next 0 inputs).map fun x => .began x.id t.ver := by rw [List.map_map]; rfl
        rw [show (k.move p).next = k.next from rfl, show (t.move p).ver = t.ver from rfl, hs', hout]
        refine ⟨Eq.trans ?_ this.1, this.2⟩
        simp only [Control.move, List.map_append]
        rfl
  | enter up kind key =>
    simp only [exec, show (t.move p).scopes = t.scopes from rfl, openScope_move,
      show (k.move p).isLive = k.isLive from rfl, show (k.move p).badFirst = k.badFirst from rfl, show (k.move p).find = k.find from rfl]
    split
    · exact ⟨end_move p k t, .inl ⟨stopped_below hk t, stopped_noMake k t⟩⟩
    · split
      · exact ⟨bug_move p { k with next := k.next + 1 } t,
          .inl ⟨bug_below (k := { k with next := k.next + 1 }) hk t, over_noMake _ t .bug (by simp) _⟩⟩
      · have hb := open_below hk (t.scopes.drop up) kind key
        refine ⟨rfl, .inl ⟨⟨run_below hb.control (task_below.mpr hs), hb.ops⟩, ?_⟩⟩
        show .make ∉ (k.openScope _ _ _).ops
        unfold Control.openScope
        split
        · simp
        · split
          · simp
          · intro hm
            rcases List.mem_append.mp hm with hm | hm
            · exact stop_noMake _ _ hm
            · obtain ⟨_, _, _, hm⟩ := news_first _ hm
              cases hm
  | exit up kind =>
    simp only [exec, show (t.move p).scopes = t.scopes from rfl, shut_move]
    have hb := shut_below hk (·.isIn (t.scopes.drop up) kind)
    exact ⟨rfl, .inl ⟨⟨run_below hb.control (task_below.mpr hs), hb.ops⟩, stop_noMake _ _⟩⟩
  | forget up kind key =>
    simp only [exec, show (t.move p).scopes = t.scopes from rfl, shut_move, show (k.move p).isLive = k.isLive from rfl]
    split
    · exact ⟨end_move p k t, .inl ⟨stopped_below hk t, stopped_noMake k t⟩⟩
    · have hb := shut_below hk fun s => s.isIn (t.scopes.drop up) kind && s.key = key
      exact ⟨rfl, .inl ⟨⟨run_below hb.control (task_below.mpr hs), hb.ops⟩, stop_noMake _ _⟩⟩
  | undo =>
    refine ⟨?_, .inl ⟨⟨run_below hk (task_below.mpr hs), backs_below k t⟩, backs_noMake k t⟩⟩
    simp only [exec, backs_move]
    rfl
  | tell what a =>
    simp only [exec, show (t.move p).regs = t.regs.map (·.move p) from rfl, reg, move_shown]
    exact ⟨rfl, .inl ⟨⟨run_below hk (task_below.mpr hs), by simp⟩, by simp⟩⟩
  | quit =>
    simp only [exec, show (k.move p).justUndid (t.move p) = k.justUndid t from rfl]
    split
    · exact ⟨undone_move p k t, .inl ⟨over_below hk rfl t (backs_below k t) _, over_noMake _ _ _ (backs_noMake _ _) _⟩⟩
    · exact ⟨end_move p k t, .inl ⟨stopped_below hk t, stopped_noMake k t⟩⟩
  | done a =>
    simp only [exec, show (t.move p).regs = t.regs.map (·.move p) from rfl, reg]
    have hv := regB a
    generalize t.regs.getD a (.num 0) = v at hv
    refine ⟨done_move p k t v, .inl ⟨over_below (a := .ok v) hk hv t ?_ _, over_noMake _ _ _ ?_ _⟩⟩
    · split <;> simp [Op.below, Cell.below, What.below, hv]
    · split <;> simp
  | fail => exact ⟨failed_move p k t, .inl ⟨over_below hk rfl t (by simp) _, over_noMake _ _ _ (by simp) _⟩⟩
  | bug => exact bug

theorem start_move (p : Nat → Nat) (k : Control) (scope fn : Nat) {job : Job} (hj : job.move p = job) (i : Int) :
    (k.move p).start scope fn job (.num i) = (k.start scope fn job (.num i)).move p := by
  unfold Control.start
  rw [show (k.move p).scopes = k.scopes from rfl, show (k.move p).code = k.code from rfl]
  cases k.scopes.find? (fun s => s.num = scope && s.live) with
  | none => rfl
  | some s =>
    cases hc : k.code with
    | nil => rfl
    | cons c rest =>
      obtain ⟨ver, code⟩ := c
      simp only
      split
      · simp [Plan.move, Control.move, Task.move, hj, newRegs, Val.move, Wait.move, Answer.move, hc]
      · rfl

theorem start_noMake (k : Control) (scope fn : Nat) (job : Job) (v : Val) : (k.start scope fn job v).ops = [] := by
  unfold Control.start
  split
  · split <;> rfl
  · rfl

theorem load_move (p : Nat → Nat) (k : Control) (new : Module) (now : Bool) :
    (k.move p).load new now = (k.load new now).move p := by
  have rests (t : Task) : (k.move p).rests (t.move p) = k.rests t := by
    obtain ⟨_, j, _, _, _, _, _, _, w, _, _, _⟩ := t
    cases j <;> cases w <;> rfl
  have full : (k.move p).full = k.full := by
    unfold Control.full
    congr 2
    funext c
    rw [show (k.move p).tasks = k.tasks.map (·.move p) from rfl, List.any_map]
    congr 1
    funext t
    exact congrArg (decide (t.ver = c.1) && !·) (rests t)
  have way (t : Task) : (k.move p).inWay new (t.move p) = k.inWay new t := by
    unfold Control.inWay
    rw [rests, full]
    rfl
  unfold Control.load
  simp only [full, show (k.move p).code = k.code from rfl, show (k.move p).scopes = k.scopes from rfl,
    show (k.move p).next = k.next from rfl]
  split
  · rfl
  · rw [stop_both p k way]
    simp only [Plan.move, List.map_append, List.map_cons, firsts_move p loads_first]
    rfl

theorem entry_move (p : Nat → Nat) (k : Control) (scope kind key : Nat) (shown : Bool) :
    (k.move p).entry scope kind key shown = (k.entry scope kind key shown).move p := by
  unfold Control.entry
  rw [show (k.move p).scopes = k.scopes from rfl, show (k.move p).find = k.find from rfl]
  split
  · rfl
  · split
    · split <;> rfl
    · rfl

theorem fetches_move (p : Nat → Nat) (t : Task) (scope name : Nat) : (t.move p).fetches scope name = t.fetches scope name := by
  obtain ⟨_, j, _, _, _, _, _, _, _, _, _, _⟩ := t
  cases j <;> rfl

theorem cancel_move (p : Nat → Nat) (k : Control) (scope name : Nat) :
    (k.move p).cancel scope name = (k.cancel scope name).move p := by
  refine stop_both p k fun t => ?_
  have : (k.move p).waited (t.move p) = k.waited t := by
    unfold Control.waited
    refine any_move (fun x => ?_) _
    obtain ⟨_, _, _, _, _, _, _, _, w, _, _, _⟩ := x
    cases w <;> simp [Task.move, Wait.move]
  rw [fetches_move, this]

theorem leave_move (p : Nat → Nat) (k : Control) (scope name : Nat) :
    (k.move p).leave scope name = (k.leave scope name).move p := by
  unfold Control.leave
  simp only [cancel_move, show (k.move p).scopes = k.scopes from rfl]
  split <;> rfl

theorem forget_move (p : Nat → Nat) (k : Control) (kept : Nat) (held : List Nat) :
    (k.move p).forget kept held = (k.forget kept held).move p := by
  have busy (s : Scope) : (k.move p).isBusy s = k.isBusy s := any_move (fun _ => rfl) _
  have goes : (k.move p).goes kept held = k.goes kept held := by
    funext s
    unfold Control.goes Control.isSpare Control.isIdle
    simp only [busy]
    rfl
  unfold Control.forget
  rw [goes, shut_move]

theorem canStart_move (p : Nat → Nat) (k : Control) : (k.move p).canStart = k.canStart := by
  funext a
  unfold Control.canStart
  congr 1
  refine any_move (fun t => ?_) _
  obtain ⟨_, j, _, _, _, _, _, _, _, _, _, _⟩ := t
  cases j <;> first | rfl | simp [Task.move, Job.move]

theorem outside_alike {k : Control} (hk : k.below n = true) (s : Step) :
    (k.move p).outside s = (k.outside s).move p ∧ Fine (k.outside s) n := by
  have none (outs : List Out) : Fine { control := k, outs } n := ⟨⟨hk, by simp⟩, by simp⟩
  have goes {t : Task} (ht : t ∈ k.tasks) {a : Answer} (ha : a.below n = true) :
      (resume { k.move p with tasks := (k.move p).tasks.filter (·.id ≠ (t.move p).id) } (t.move p) (a.move p)).tidy
        = ((resume { k with tasks := k.tasks.filter (·.id ≠ t.id) } t a).tidy).move p ∧
      Fine (resume { k with tasks := k.tasks.filter (·.id ≠ t.id) } t a).tidy n := by
    have hk2 : ({ k with tasks := k.tasks.filter (·.id ≠ t.id) } : Control).below n = true := by
      rw [all_below] at hk ⊢
      intro x hx
      refine hk x ?_
      rcases List.mem_append.mp hx with hx | hx
      · exact List.mem_append.mpr (.inl hx)
      · exact List.mem_append.mpr (.inr (List.mem_filter.mp hx).1)
    have htb := all_below.mp hk t (List.mem_append.mpr (.inr ht))
    constructor
    · rw [← tidy_move, ← resume_move]
      congr 2
      simp only [Control.move]
      congr 1
      exact filter_move (fun _ => rfl) _
    · refine tidy_fine ⟨resume_below hk2 htb ha, ?_⟩
      cases a with
      | ok => simp [resume]
      | failed =>
        simp only [resume]
        split
        · exact over_noMake _ _ _ (backs_noMake _ _) _
        · simp
      | undone => exact over_noMake _ _ _ (backs_noMake _ _) _
      | bug => exact over_noMake _ _ _ (by simp) _
  cases s with
  | event scope fn input => exact ⟨start_move p k scope fn rfl input, start_below hk scope fn .event rfl, by simp [Control.outside, start_noMake]⟩
  | wake id =>
    simp only [Control.outside]
    rw [show (k.move p).tasks.find? (·.id = id) = (k.tasks.find? (·.id = id)).map (·.move p) from find_move (fun _ => rfl) _]
    cases hf : k.tasks.find? (·.id = id) with
    | none => exact ⟨rfl, none _⟩
    | some t =>
      have ht := List.mem_of_find?_eq_some hf
      have hw := (task_below.mp (all_below.mp hk t (List.mem_append.mpr (.inr ht)))).2.2
      simp only [Option.map_some, show (t.move p).wait = t.wait.move p from rfl]
      cases hwait : t.wait with
      | got a => rw [hwait] at hw; exact goes ht hw
      | _ => exact ⟨rfl, none _⟩
  | answer call a =>
    simp only [Control.outside]
    have hq (t : Task) : decide ((t.move p).wait = .call call) = decide (t.wait = .call call) := by
      obtain ⟨_, _, _, _, _, _, _, _, w, _, _, _⟩ := t
      cases w <;> simp [Task.move, Wait.move]
    rw [show (k.move p).tasks.find? (·.wait = .call call) = (k.tasks.find? (·.wait = .call call)).map (·.move p) from find_move hq _]
    cases hf : k.tasks.find? (·.wait = .call call) with
    | none => exact ⟨rfl, none _⟩
    | some t =>
      have ht := List.mem_of_find?_eq_some hf
      cases a with
      | none => exact goes ht (a := .failed) rfl
      | some n => exact goes ht (a := .ok (.num n)) rfl
  | refresh scope name =>
    have hq (t : Task) : (t.move p).fetches scope name = t.fetches scope name := by
      obtain ⟨_, j, _, _, _, _, _, _, _, _, _, _⟩ := t
      cases j <;> rfl
    simp only [Control.outside]
    rw [show (k.move p).tasks.find? (·.fetches scope name) = (k.tasks.find? (·.fetches scope name)).map (·.move p) from find_move hq _]
    cases hf : k.tasks.find? (·.fetches scope name) with
    | none => exact ⟨start_move p k scope name rfl (k.keyOf scope), start_below hk scope name _ rfl, by simp [start_noMake]⟩
    | some t =>
      simp only [Option.map_some, show (t.move p).ver = t.ver from rfl, show (k.move p).code = k.code from rfl]
      split
      · exact ⟨rfl, none _⟩
      · have hs := stop_below hk (·.fetches scope name)
        have h2 := start_below (i := k.keyOf scope) hs.control scope name (.source name) rfl
        constructor
        · rw [← tidy_move, stop_move p k hq]
          congr 1
          unfold Plan.andThen
          simp only [Plan.move, show ∀ c : Control, (c.move p).keyOf scope = c.keyOf scope from fun _ => rfl,
            start_move p _ scope name (job := .source name) rfl, List.map_append]
        · refine tidy_fine ⟨⟨h2.control, fun op ho => ?_⟩, ?_⟩
          · rcases List.mem_append.mp ho with ho | ho
            · exact hs.ops op ho
            · exact h2.ops op ho
          · simp only [Plan.andThen, start_noMake, List.append_nil]
            exact stop_noMake _ _
  | leave scope name =>
    have he := leave_ops k scope name
    have hs := stop_below hk fun t => t.fetches scope name && !k.waited t
    refine ⟨by simp only [Control.outside, leave_move, tidy_move], tidy_fine ⟨⟨?_, he.1 ▸ hs.ops⟩, he.1 ▸ stop_noMake _ _⟩⟩
    have hc := hs.control
    unfold Control.below at hc ⊢
    rw [he.2.1, he.2.2.1]
    exact hc
  | entry scope kind key shown =>
    have he := entry_tasks k scope kind key shown
    refine ⟨entry_move p k scope kind key shown, ⟨⟨?_, ?_⟩, ?_⟩⟩
    · show (k.entry ..).control.below n = true
      unfold Control.below at hk ⊢
      rw [he.1, he.2.1]
      exact hk
    · show ∀ op ∈ (k.entry scope kind key shown).ops, _
      rw [he.2.2.2.2]; simp
    · show ¬Op.make ∈ (k.entry scope kind key shown).ops
      rw [he.2.2.2.2]; simp
  | on scope fn =>
    simp only [Control.outside, canStart_move]
    split
    · exact ⟨start_move p k scope fn rfl 0, start_below hk scope fn _ rfl, by simp [start_noMake]⟩
    · exact ⟨rfl, none _⟩
  | forget kept held =>
    exact ⟨by simp only [Control.outside, forget_move, tidy_move], tidy_fine ⟨shut_below hk _, stop_noMake (k.closing _) _⟩⟩
  | load new now =>
    refine ⟨by simp only [Control.outside, load_move, tidy_move], tidy_fine ⟨load_below hk new now, ?_⟩⟩
    unfold Control.load
    simp only
    split
    · simp
    · intro hm
      rcases List.mem_append.mp hm with hm | hm
      · exact stop_noMake _ _ hm
      · rcases List.mem_cons.mp hm with hm | hm
        · cases hm
        · obtain ⟨_, _, _, hm⟩ := loads_first _ hm
          cases hm
  | go => exact ⟨rfl, none _⟩
  | move => exact ⟨rfl, none _⟩
  | cut => exact ⟨rfl, none _⟩
  | cancel => exact ⟨rfl, none _⟩
  | put => exact ⟨rfl, none _⟩
  | fetch => exact ⟨rfl, none _⟩

theorem put_move (p : Nat → Nat) (k : Control) (scope name : Nat) (n : Int) :
    (k.put scope name n).map (·.move p) = k.put scope name n ∧ ∀ op ∈ k.put scope name n, op.below r = true ∧ op ≠ .make := by
  unfold Control.put
  split
  · refine ⟨?_, by simp [Op.below]⟩
    simp [Op.move]
  · simp

/-- What the engine does by itself, in both engines -/
theorem own_alike {k : Control} (hk : k.below n = true) (s : Step) :
    (k.move p).own s = (k.own s).map (·.move p) ∧ ∀ x, k.own s = some x → Fine x n := by
  cases s with
  | cancel scope name =>
    refine ⟨by simp only [Control.own, cancel_move, tidy_move, Option.map_some], fun x hx => ?_⟩
    cases hx
    exact tidy_fine ⟨stop_below hk _, stop_noMake _ _⟩
  | put scope name i =>
    have hp := put_move p k scope name i (r := n)
    refine ⟨?_, fun x hx => ?_⟩
    · simp only [Control.own, Option.map_some, Plan.move, hp.1]
      rfl
    · cases hx
      exact ⟨⟨hk, fun op ho => (hp.2 op ho).1⟩, fun ho => (hp.2 _ ho).2 rfl⟩
  | fetch scope name loading =>
    have ops : ∀ op ∈ (loading.elim [] fun x => k.put scope x 1), op.below n = true ∧ op ≠ .make := by
      cases loading with
      | none => simp
      | some x => exact (put_move p k scope x 1).2
    have moved : (loading.elim [] fun x => k.put scope x 1).map (·.move p) = loading.elim [] fun x => k.put scope x 1 := by
      cases loading with
      | none => rfl
      | some x => exact (put_move p k scope x 1 (r := n)).1
    have hq : (k.move p).tasks.any (·.fetches scope name) = k.tasks.any (·.fetches scope name) :=
      any_move (fun t => fetches_move p t scope name) _
    have start := start_move p k scope name (job := .source name) rfl (k.keyOf scope)
    refine ⟨?_, fun x hx => ?_⟩
    · simp only [Control.own, hq, Option.map_some, show (k.move p).keyOf = k.keyOf from rfl, start,
        show (k.move p).put = k.put from rfl]
      split
      · rfl
      · simp only [Plan.move, List.map_append, moved]
    · cases hx
      split
      · exact ⟨⟨hk, by simp⟩, by simp⟩
      · have hb := start_below (i := k.keyOf scope) hk scope name (.source name) rfl
        refine ⟨⟨hb.control, fun op ho => ?_⟩, fun ho => ?_⟩
        · rcases List.mem_append.mp ho with ho | ho
          · exact (ops op ho).1
          · exact hb.ops op ho
        · rcases List.mem_append.mp ho with ho | ho
          · exact (ops _ ho).2 rfl
          · rw [start_noMake] at ho; cases ho
  | _ => exact ⟨rfl, fun _ hx => by cases hx⟩

theorem nextAfter_move (p : Nat → Nat) (k : Control) : (k.move p).nextAfter = k.nextAfter := by
  unfold Control.nextAfter
  rw [canStart_move]
  rfl

theorem acts_move (p : Nat → Nat) (k : Control) (s : Step) : (k.move p).acts s = (k.acts s).map (·.move p) := by
  unfold Control.acts
  rw [nextAfter_move]
  cases hr : k.running with
  | some t =>
    simp only [Control.move, hr, Option.map_some]
    split <;> rfl
  | none =>
    simp only [Control.move, hr, Option.map_none]
    split
    · rfl
    · cases s with
      | wake id =>
        simp only [find_move (p := p) (q := fun t => decide (t.id = id)) (fun _ => rfl)]
        cases k.tasks.find? fun t => decide (t.id = id) with
        | none => rfl
        | some t =>
          have : (t.move p).ready = t.ready := by
            obtain ⟨_, _, _, _, _, _, _, _, w, _, _, _⟩ := t
            cases w <;> rfl
          simp only [Option.map_some, Option.filter_some, this]
          split <;> rfl
      | answer call a =>
        refine find_move (fun t => ?_) _
        obtain ⟨_, _, _, _, _, _, _, _, w, _, _, _⟩ := t
        cases w <;> simp [Task.move, Wait.move]
      | _ => rfl

/-- What a step means for the starts with `after` has nothing to do with rows. -/
theorem notice_move (p : Nat → Nat) (x : Plan) (k : Control) {m m' : Mem} (h : m.notes = m'.notes.map (·.move p)) (s : Step) :
    (x.move p).notice (k.move p) m s = (x.notice k m' s).move p := by
  have old (t : Task) (op : Op) : (op.move p).tookOld (t.move p) m = op.tookOld t m' := by
    cases op with
    | back task part => simp only [Op.move, Op.tookOld, h, List.any_map]; rfl
    | _ => rfl
  have takes (op : Op) : (op.move p).takesBack = op.takesBack := by cases op <;> rfl
  have changes (t : Task) : (x.move p).changes (t.move p) m = x.changes t m' := by
    simp only [Plan.changes, Plan.move, List.any_map]
    congr 2
    funext op
    exact old t op
  have keeps (t : Task) : (x.move p).keeps (t.move p) m = x.keeps t m' := by
    simp only [Plan.keeps, Plan.move, List.any_map, h]
    congr 2
    · congr 2
      funext op
      exact takes op
    · congr 1
      funext op
      cases op <;> rfl
  have rests : (x.move p).control.running.isNone = x.control.running.isNone := by simp [Plan.move, Control.move]
  have idle : (k.move p).running.isNone = k.running.isNone := by simp [Control.move]
  unfold Plan.notice
  rw [acts_move, nextAfter_move, rests, idle]
  cases k.acts s with
  | none => rfl
  | some t =>
    simp only [Option.map_some, changes, keeps]
    rfl

/-- The same step in both engines, apart from cleanup: they stay alike and show the same. -/
theorem plan_alike (h : Alike p e f) (s : Step) :
    let x := plan e.control e.mem s
    let y := plan f.control f.mem s
    x.outs = y.outs ∧ ∃ q, Alike q ⟨x.control, x.ops.foldl Mem.act e.mem⟩ ⟨y.control, y.ops.foldl Mem.act f.mem⟩ := by
  have noticed {x y : Plan} (hx : x = y.move p) :
      (x.notice e.control e.mem s).control = (y.notice f.control f.mem s).control.move p := by
    rw [hx, h.control, notice_move p y f.control h.mem.notes s]; rfl
  have fine {x y : Plan} (hx : x = y.move p) (hy : Fine y f.mem.rows) :
      x.outs = y.outs ∧ ∃ q, Alike q ⟨(x.notice e.control e.mem s).control, x.ops.foldl Mem.act e.mem⟩
        ⟨(y.notice f.control f.mem s).control, y.ops.foldl Mem.act f.mem⟩ := by
    have hn := noticed hx
    subst hx
    have := acts_alike h.mem y.ops hy.below.ops hy.noMake
    exact ⟨rfl, this.1.again hn (this.2 ▸ hy.below.control)⟩
  have same (outs : List Out) : Fine { control := f.control, outs } f.mem.rows := ⟨⟨h.below, by simp⟩, by simp⟩
  show (act e.control e.mem s).outs = (act f.control f.mem s).outs ∧
    ∃ q, Alike q ⟨((act e.control e.mem s).notice e.control e.mem s).control, (act e.control e.mem s).ops.foldl Mem.act e.mem⟩
      ⟨((act f.control f.mem s).notice f.control f.mem s).control, (act f.control f.mem s).ops.foldl Mem.act f.mem⟩
  cases hr : f.control.running with
  | none =>
    have hr' : e.control.running = none := by rw [h.control]; simp [Control.move, hr]
    have hd : e.control.nextAfter = f.control.nextAfter := by rw [h.control, nextAfter_move]
    have own := own_alike (p := p) h.below s
    rw [← h.control] at own
    cases ho : f.control.own s with
    | some x =>
      have he : act e.control e.mem s = x.move p := by simp only [act, hr', own.1, ho, Option.map_some]
      have hf : act f.control f.mem s = x := by simp only [act, hr, ho]
      rw [he, hf]
      exact fine rfl (own.2 x ho)
    | none =>
    have ho' : e.control.own s = none := by rw [own.1, ho]; rfl
    cases hn : f.control.nextAfter with
    | none =>
      have he : act e.control e.mem s = e.control.outside s := by simp only [act, hr', ho', hd, hn]
      have hf : act f.control f.mem s = f.control.outside s := by simp only [act, hr, ho, hn]
      have := outside_alike (p := p) h.below s
      rw [he, hf]
      exact fine (h.control ▸ this.1) this.2
    | some a =>
      obtain ⟨scope, fn⟩ := a
      let k : Control := { f.control with due := f.control.due.erase (scope, fn) }
      by_cases hs : s = .go
      · have he : act e.control e.mem s = (k.move p).start scope fn (.on fn) (.num 0) := by
          rw [hs, act_after hr' (hd.trans hn), h.control]; rfl
        have hf : act f.control f.mem s = k.start scope fn (.on fn) (.num 0) := hs ▸ act_after hr hn _
        rw [he, hf]
        exact fine (start_move p k scope fn rfl 0)
          ⟨start_below (k := k) h.below scope fn _ rfl, by simp [start_noMake]⟩
      · have he : act e.control e.mem s = { control := e.control, outs := [.refused] } := by
          simp only [act, hr', ho', hd, hn, hs, ite_false]
        have hf : act f.control f.mem s = { control := f.control, outs := [.refused] } := by
          simp only [act, hr, ho, hn, hs, ite_false]
        rw [he, hf]
        exact fine (by rw [h.control]; rfl) (same _)
  | some t =>
    have hrun : e.control.running = some (t.move p) := by rw [h.control]; simp [Control.move, hr]
    have fetch : e.control.fetch (t.move p) = f.control.fetch t := by rw [h.control]; rfl
    by_cases hs : s = .go
    · cases hi : f.control.fetch t with
      | none =>
        have he : act e.control e.mem s = { control := e.control, outs := [.lost] } := by
          simp only [act, hrun, hs, ite_true, fetch, hi]
        have hf : act f.control f.mem s = { control := f.control, outs := [.lost] } := by
          simp only [act, hr, hs, ite_true, hi]
        rw [he, hf]
        exact fine (by rw [h.control]; rfl) (same _)
      | some i =>
        have he : act e.control e.mem s = (exec { f.control.move p with running := none } e.mem (t.move p) i).tidy := by
          rw [hs, act_task hrun (fetch.trans hi), h.control]
        have hf : act f.control f.mem s = (exec { f.control with running := none } f.mem t i).tidy := hs ▸ act_task hr hi _
        have ht := all_below.mp h.below t (by simp [hr])
        have hk : ({ f.control with running := none } : Control).below f.mem.rows = true := by
          rw [all_below]
          exact fun x hx => all_below.mp h.below x (List.mem_append.mpr (.inr (by simpa using hx)))
        have hx := exec_alike h hk ht i
        have hm : act e.control e.mem s = (act f.control f.mem s).move p := by
          rw [he, hf, ← tidy_move, ← hx.1]; rfl
        rcases hx.2 with hy | ⟨hops, hb, hrun⟩
        · exact fine hm (hf ▸ tidy_fine hy)
        · have hn := noticed hm
          have ht : (exec { f.control with running := none } f.mem t i).tidy = exec { f.control with running := none } f.mem t i := by
            unfold Plan.tidy; rw [ite_eq_left hrun]
          rw [ht] at hf
          refine ⟨by rw [hm]; rfl, ?_⟩
          have hops' : (act f.control f.mem s).ops = [.make] := by rw [hf, hops]
          have hops'' : (act e.control e.mem s).ops = [.make] := by rw [hm]; simp [Plan.move, hops', Op.move]
          rw [hn, hops', hops'']
          refine (make_alike h.mem h.next).again rfl ?_
          show (act f.control f.mem s).control.below _ = true
          rw [hf]
          exact hb
    · have he : act e.control e.mem s = { control := e.control, outs := [.refused] } := by
        simp only [act, hrun, hs, ite_false]
      have hf : act f.control f.mem s = { control := f.control, outs := [.refused] } := by
        simp only [act, hr, hs, ite_false]
      rw [he, hf]
      exact fine (by rw [h.control]; rfl) (same _)

/-! ## Cleanup in the second engine only -/

theorem Val.move_move (p q : Nat → Nat) (v : Val) : (v.move q).move p = v.move fun r => p (q r) := by cases v <;> rfl
theorem Cell.move_move (p q : Nat → Nat) (c : Cell) : (c.move q).move p = c.move fun r => p (q r) := by cases c <;> rfl
theorem Task.move_move (p q : Nat → Nat) (t : Task) : (t.move q).move p = t.move fun r => p (q r) := by
  obtain ⟨_, j, _, _, _, _, _, _, w, _, _, _⟩ := t
  simp only [Task.move, List.map_map]
  congr 1
  · cases j <;> simp [Job.move, Val.move_move]
  · exact List.map_congr_left fun v _ => Val.move_move p q v
  · cases w with
    | got a => cases a <;> simp [Wait.move, Answer.move, Val.move_move]
    | _ => rfl

theorem Control.move_move (p q : Nat → Nat) (k : Control) : (k.move q).move p = k.move fun r => p (q r) := by
  simp only [Control.move, List.map_map, Option.map_map]
  congr 1
  · exact List.map_congr_left fun t _ => Task.move_move p q t
  · cases k.running <;> simp [Task.move_move]

theorem Val.move_id (v : Val) : (v.move fun r => r) = v := by cases v <;> rfl
theorem Cell.move_id (c : Cell) : (c.move fun r => r) = c := by cases c <;> rfl
theorem Note.move_id (n : Note) : (n.move fun r => r) = n := by simp only [Note.move, Cell.move_id, Val.move_id]
theorem Task.move_id (t : Task) : (t.move fun r => r) = t := by
  obtain ⟨_, j, _, _, _, _, _, _, w, _, _, _⟩ := t
  simp only [Task.move, Val.move_id, List.map_id']
  congr 1
  · cases j <;> simp [Job.move, Val.move_id]
  · cases w with
    | got a => cases a <;> simp [Wait.move, Answer.move, Val.move_id]
    | _ => rfl

theorem Control.move_id (k : Control) : (k.move fun r => r) = k := by
  simp only [Control.move, Task.move_id, List.map_id']
  cases k with | mk _ _ _ _ r => cases r <;> simp

theorem places_lt (hi : i < n) (hj : j < n) : places i j r < n ↔ r < n := by unfold places; (repeat' split) <;> omega

theorem Val.below_places (hi : i < n) (hj : j < n) (v : Val) : (v.move (places i j)).below n = v.below n := by
  cases v <;> simp [Val.move, Val.below, places_lt hi hj]

theorem Cell.below_places (hi : i < n) (hj : j < n) (c : Cell) : (c.move (places i j)).below n = c.below n := by
  cases c <;> simp [Cell.move, Cell.below, places_lt hi hj]

theorem Task.below_places (hi : i < n) (hj : j < n) {t : Task} (h : t.below n = true) : (t.move (places i j)).below n = true := by
  have hs := task_below.mp h
  refine task_below.mpr ⟨?_, ?_, ?_⟩
  · have := hs.1
    cases hj' : t.job <;> simp only [hj', Task.move, Job.move, Job.below] at *
    rw [Val.below_places hi hj]; exact this
  · intro v hv
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hv
    rw [Val.below_places hi hj]
    exact hs.2.1 x hx
  · have := hs.2.2
    cases hw : t.wait with
    | got a =>
      cases a <;> simp only [hw, Task.move, Wait.move, Answer.move, Wait.below, Answer.below] at *
      rw [Val.below_places hi hj]; exact this
    | _ => simp [hw, Task.move, Wait.move, Wait.below]

theorem move_alike (h : Alike p e f) (hi : i < f.mem.rows) (hj : j < f.mem.rows) :
    Alike (fun r => p (places i j r)) e ⟨f.control.move (places i j), f.mem.move (places i j)⟩ := by
  have twice := places_twice i j
  have rows : (f.mem.move (places i j)).rows = f.mem.rows := rfl
  constructor
  · refine ⟨?_, ?_, ?_, ?_, ?_, ?_, h.mem.free, ?_⟩
    · intro a b he
      have := congrArg (places i j) (h.mem.inj _ _ he)
      simpa only [twice] using this
    · exact fun r hr => h.mem.old _ ((places_lt hi hj).mpr hr)
    · rw [h.mem.notes]
      simp only [Mem.move, List.map_map]
      refine List.map_congr_left fun n _ => ?_
      simp only [Function.comp, Note.move, Cell.move_move, Val.move_move, twice]
    · intro c hc
      have hc' : (c.move (places i j)).below f.mem.rows = true := by rw [Cell.below_places hi hj]; exact hc
      have := h.mem.cells _ hc'
      rw [Cell.move_move] at this
      rw [this]
      show _ = (look c (f.mem.cells.map fun (c, v) => (c.move (places i j), v.move (places i j)))).move _
      rw [look_move twice, Val.move_move]
      simp only [twice]
    · intro n hn
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hn
      have := h.mem.notesBelow x hx
      simp only [Note.below, Note.move, Bool.and_eq_true, rows, Cell.below_places hi hj, Val.below_places hi hj] at this ⊢
      exact this
    · intro c
      show Val.below _ (look c (f.mem.cells.map fun (c, v) => (c.move (places i j), v.move (places i j)))) = true
      rw [look_move twice, rows, Val.below_places hi hj]
      exact h.mem.cellsBelow _
    · intro r name hr
      show look _ (f.mem.cells.map fun (c, v) => (c.move (places i j), v.move (places i j))) = _
      rw [look_move twice]
      have : f.mem.rows ≤ places i j r := Nat.le_of_not_lt fun hl => absurd ((places_lt hi hj).mp hl) (Nat.not_lt_of_le hr)
      simp only [Cell.move, h.mem.free' _ name this, Val.move]
  · show p (places i j f.mem.rows) = _
    have : places i j f.mem.rows = f.mem.rows := by
      unfold places
      rw [ite_eq_right (by omega), ite_eq_right (by omega)]
    rw [this, h.next]
  · rw [h.control, Control.move_move]
    simp only [twice]
  · show (f.control.move _).below _ = true
    rw [all_below]
    intro t ht
    have : t ∈ (f.control.running.toList ++ f.control.tasks).map (·.move (places i j)) := by
      cases hr : f.control.running <;> simpa [Control.move, hr] using ht
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp this
    exact Task.below_places hi hj (all_below.mp h.below x hx)

theorem look_mem (c : Cell) (cells : Cells) : look c cells = .num 0 ∨ (c, look c cells) ∈ cells := by
  induction cells with
  | nil => exact .inl rfl
  | cons x rest ih =>
    simp only [look]
    split
    · next hc => exact .inr (by simp [← hc])
    · exact ih.imp id fun h => List.mem_cons_of_mem _ h

theorem cut_alike (h : Alike p e f) (hc : f.control.below n = true) (hm : f.mem.canCut n = true) :
    ∃ q, Alike q e ⟨f.control, f.mem.cut n⟩ := by
  simp only [Mem.canCut, Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true, Bool.or_eq_true, Bool.not_eq_eq_eq_not,
    Bool.not_true] at hm
  obtain ⟨⟨hn, hnotes⟩, hcells⟩ := hm
  refine MemAlike.again (k := e.control) (m := e.mem) (p := p) ?_ h.control hc
  have cut (c : Cell) : look c (f.mem.cut n).cells = if c.below n then look c f.mem.cells else .num 0 := look_filter
  refine ⟨h.mem.inj, fun r hr => h.mem.old r (Nat.lt_of_lt_of_le hr hn), h.mem.notes, ?_, hnotes, ?_, h.mem.free, ?_⟩
  · intro c (hb : c.below n = true)
    rw [cut, ite_eq_left hb]
    exact h.mem.cells c (Cell.below_mono hb hn)
  · intro c
    show Val.below n _ = true
    rw [cut]
    split
    · next hb =>
      rcases look_mem c f.mem.cells with h0 | hin
      · rw [h0]; rfl
      · rcases hcells _ hin with hx | hx
        · simp only at hx; rw [hb] at hx; cases hx
        · exact hx
    · rfl
  · intro r name (hr : n ≤ r)
    rw [cut, ite_eq_right]
    simp only [Cell.below, decide_eq_true_eq]
    omega

/-! ## Every order of steps -/

def Step.cleans : Step → Bool
  | .move .. => true
  | .cut _ => true
  | _ => false

theorem alike_shown (h : Alike p e f) (steps : List Step) : e.shown (steps.filter (!·.cleans)) = f.shown steps ∧
    ∃ q, Alike q (e.run (steps.filter (!·.cleans))) (f.run steps) := by
  induction steps generalizing e f p with
  | nil => exact ⟨rfl, p, h⟩
  | cons s rest ih =>
    by_cases hs : s.cleans = true
    · rw [List.filter_cons, ite_eq_right (by simp [hs])]
      have : (f.step s).2 = [] ∧ ∃ q, Alike q e (f.step s).1 := by
        cases s with
        | move i j =>
          simp only [Engine.step]
          split
          · next hb =>
            simp only [Bool.and_eq_true, decide_eq_true_eq] at hb
            exact ⟨rfl, _, move_alike h hb.1 hb.2⟩
          · exact ⟨rfl, p, h⟩
        | cut n =>
          simp only [Engine.step]
          split
          · next hb =>
            simp only [Bool.and_eq_true] at hb
            exact ⟨rfl, cut_alike h hb.1 hb.2⟩
          · exact ⟨rfl, p, h⟩
        | _ => cases hs
      obtain ⟨ho, q, hq⟩ := this
      have := ih hq
      simp only [Engine.shown, ho, List.nil_append]
      exact this
    · rw [List.filter_cons, ite_eq_left (by simp [hs])]
      have hp := plan_alike h s
      have he : e.step s = (⟨(plan e.control e.mem s).control, (plan e.control e.mem s).ops.foldl Mem.act e.mem⟩, (plan e.control e.mem s).outs) := by
        cases s <;> first | rfl | exact absurd rfl hs
      have hf : f.step s = (⟨(plan f.control f.mem s).control, (plan f.control f.mem s).ops.foldl Mem.act f.mem⟩, (plan f.control f.mem s).outs) := by
        cases s <;> first | rfl | exact absurd rfl hs
      obtain ⟨ho, q, hq⟩ := hp
      simp only [Engine.shown, he, hf]
      have := ih hq
      exact ⟨by rw [ho, this.1], by simpa only [Engine.run, List.foldl_cons, he, hf] using this.2⟩

/-- **Cleanup changes nothing that the outside can see**: with it or without it, at any point and as often as it likes,
every step shows the same. That covers what tasks read, because they can send it out. -/
theorem cleanup_unseen (m : Module) (steps : List Step) :
    (Engine.begin m).shown (steps.filter (!·.cleans)) = (Engine.begin m).shown steps := by
  refine (alike_shown (p := fun r => r) ⟨?_, rfl, (Control.move_id _).symm, rfl⟩ steps).1
  have empty : MemAlike (fun r => r) {} {} := ⟨fun _ _ h => h, fun _ h => h, rfl, fun c _ => rfl, by simp,
    fun _ => rfl, fun _ _ _ => rfl, fun _ _ _ => rfl⟩
  have firsts : ∀ op ∈ m.first (fun _ _ => true) 1 0, ∃ scope name n, op = .first scope name n :=
    fun op hop => ⟨1, first_ops _ _ _ _ op hop⟩
  have := (acts_alike empty (m.first (fun _ _ => true) 1 0) (fun op hop => by
    obtain ⟨_, _, _, rfl⟩ := firsts op hop; rfl) (fun hop => by
    obtain ⟨_, _, _, he⟩ := firsts _ hop; cases he)).1
  rwa [firsts_move _ firsts] at this

end Drip.Live
