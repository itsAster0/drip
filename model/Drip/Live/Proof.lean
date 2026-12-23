import Drip.Live.Parts
import Drip.Live.Undo

/-! What holds for every order of steps, about scopes, answers and versions. The words are in `docs/live.md`. -/

namespace Drip.Live

/-- An engine that some app reached, in any way -/
def Reached (e : Engine) : Prop := ∃ m steps, e = (Engine.begin m).run steps

theorem Reached.good (h : Reached e) : Good e.control ∧ Tidy e.control := by
  obtain ⟨m, steps, rfl⟩ := h
  have := run_good (begin_good m).1 (begin_good m).2 steps
  exact ⟨this.1.1, this.2⟩

theorem Reached.nest (h : Reached e) : Nest e.control := by
  obtain ⟨m, steps, rfl⟩ := h
  exact run_nest (begin_good m).1 (begin_good m).2 (begin_nest m) steps

theorem Reached.after (h : Reached e) (steps : List Step) : After e.control (e.run steps).control :=
  (run_good h.good.1 h.good.2 steps).1.2

theorem Reached.run (h : Reached e) (steps : List Step) : Reached (e.run steps) := by
  obtain ⟨m, before, rfl⟩ := h
  exact ⟨m, before ++ steps, by simp [Engine.run]⟩

/-! ## Answers -/

theorem nobody_waits {e : Engine} (h : ∀ t ∈ e.control.tasks, t.wait ≠ .call c) (a : Option Int) :
    (e.step (.answer c a)).1 = e := by
  have hf : e.control.tasks.find? (·.wait = .call c) = none := by
    rw [List.find?_eq_none]
    intro t ht
    simpa using h t ht
  simp only [Engine.step, plan]
  split
  · simp
  · simp only [Control.outside, hf, List.foldl_nil]

/-- **Once nobody waits for a call, its answer changes nothing, now or ever after.** That is so after the first answer,
after a scope closed, and for a run that was stopped. -/
theorem late_answer (h : Reached e) (used : c < e.control.next) (nobody : ∀ t ∈ e.control.tasks, t.wait ≠ .call c)
    (steps : List Step) (a : Option Int) : ((e.run steps).step (.answer c a)).1 = e.run steps := by
  apply nobody_waits
  intro t ht hw
  rcases (h.after steps).calls t ht c hw with ⟨x, hx, hxw, _⟩ | hc
  · exact nobody x hx hxw
  · exact absurd hc (Nat.not_le_of_lt used)

/-- Two that wait for the same call are one. -/
theorem one_waits (h : Good k) (ha : a ∈ k.tasks) (hb : b ∈ k.tasks) (hwa : a.wait = .call c) (hwb : b.wait = .call c) :
    a = b := by
  refine Classical.byContradiction fun hne => ?_
  exact (apart_of_mem h.tasks.apart (List.mem_append.mpr (.inr ha)) (List.mem_append.mpr (.inr hb)) hne).2.1 c hwa hwb

/-- **An answer for a closed scope changes nothing**, also when the scope was opened again with the same key. -/
theorem closed_answer (h : Reached e) (ht : t ∈ e.control.tasks) (hw : t.wait = .call c) (hn : n ∈ t.scopes)
    (steps : List Step) (closed : (e.run steps).control.isLive n = false) (a : Option Int) :
    ((e.run steps).step (.answer c a)).1 = e.run steps := by
  apply nobody_waits
  intro t' ht' hw'
  rcases (h.after steps).calls t' ht' c hw' with ⟨x, hx, hxw, hs⟩ | hc
  · have := one_waits h.good.1 ht hx hw hxw
    subst this
    have := (h.run steps).good.1.live t' ht' n (hs.2.2.1 ▸ hn)
    rw [closed] at this
    cases this
  · have := (h.good.1.tasks.known t (List.mem_append.mpr (.inr ht))).2.1 c hw
    exact absurd hc (Nat.not_le_of_lt this)

/-- A closed scope never opens again: the same key gets a new number. -/
theorem closed_stays (h : Reached e) (old : n < e.control.next) (closed : e.control.isLive n = false) (steps : List Step) :
    (e.run steps).control.isLive n = false := by
  cases hl : (e.run steps).control.isLive n with
  | false => rfl
  | true =>
    rcases (h.after steps).live n hl with hl | hl
    · rw [closed] at hl; cases hl
    · exact absurd hl (Nat.not_le_of_lt old)

theorem resume_tasks (k : Control) (t : Task) (a : Answer) :
    ∀ t' ∈ (resume k t a).tidy.control.tasks, ∃ x ∈ k.tasks, From x t' := by
  have tidy (p : Plan) : p.tidy.control.tasks = p.control.tasks := by unfold Plan.tidy; split <;> rfl
  rw [tidy]
  have over (a : Answer) (ops : List Op) (out : Out) : ∀ t' ∈ (k.over t a ops out).control.tasks, ∃ x ∈ k.tasks, From x t' := by
    intro t' ht
    obtain ⟨f, q, hf, he⟩ := over_tasks k t a ops out
    rw [he] at ht
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
    exact ⟨x, (List.mem_filter.mp hx).1, hf x⟩
  cases a with
  | ok v => exact fun t' ht => ⟨t', ht, .rfl, fun _ h => h⟩
  | failed =>
    simp only [resume]
    split
    · exact over _ _ _
    · exact fun t' ht => ⟨t', ht, .rfl, fun _ h => h⟩
  | undone => exact over _ _ _
  | bug => exact over _ _ _

/-- After an answer that came through, nobody waits for that call. So with `late_answer`, a second one changes nothing. -/
theorem answered (h : Reached e) (idle : e.control.running = none) (a : Option Int) :
    ∀ t ∈ (e.step (.answer c a)).1.control.tasks, t.wait ≠ .call c := by
  intro t' ht' hw'
  simp only [Engine.step, plan, idle, Control.outside] at ht'
  split at ht'
  · next t hf =>
    have ht := List.mem_of_find?_eq_some hf
    have hw : t.wait = .call c := by simpa using List.find?_some hf
    obtain ⟨x, hx, hs⟩ := resume_tasks _ t _ t' ht'
    have hx := List.mem_filter.mp hx
    have := one_waits h.good.1 ht hx.1 hw (hs.2 c hw')
    subst this
    simp at hx
  · next hf =>
    have := List.find?_eq_none.mp hf t' ht'
    simp [hw'] at this

/-! ## Versions -/

theorem same_version {code : List (Nat × Module)} (h : code.Pairwise (·.1 ≠ ·.1)) (ha : a ∈ code) (hb : b ∈ code)
    (he : a.1 = b.1) : a = b := by
  induction h with
  | nil => simp at ha
  | cons hx _ ih =>
    rcases List.mem_cons.mp ha with rfl | ha' <;> rcases List.mem_cons.mp hb with rfl | hb'
    · rfl
    · exact absurd he (hx _ hb')
    · exact absurd he.symm (hx _ ha')
    · exact ih ha' hb'

/-- **At most two versions are loaded.** -/
theorem two_versions (h : Reached e) : e.control.code.length ≤ 2 := h.good.2.two

/-- **Between events, each version but the newest is there because a task needs it.** -/
theorem old_code_is_used (h : Reached e) (idle : e.control.running = none) :
    ∀ c ∈ e.control.code.drop 1, ∃ t ∈ e.control.tasks, t.ver = c.1 := by
  intro c hc
  obtain ⟨t, ht, hv⟩ := List.any_eq_true.mp (h.good.2.used idle c hc)
  exact ⟨t, ht, by simpa using hv⟩

/-- **The code of a task is there**, whether it runs or waits. -/
theorem code_there (h : Reached e) (ht : t ∈ e.control.all) : (e.control.fetch t).isSome := by
  obtain ⟨_, _, m, hm, hf⟩ := h.good.1.tasks.known t ht
  have hc : e.control.code.find? (·.1 = t.ver) = some (t.ver, m) := by
    cases hx : e.control.code.find? (·.1 = t.ver) with
    | none => exact absurd (List.find?_eq_none.mp hx _ hm) (by simp)
    | some c =>
      have hv : c.1 = t.ver := by simpa using List.find?_some hx
      rw [same_version h.good.1.codeNums (List.mem_of_find?_eq_some hx) hm hv]
  obtain ⟨f, hf, hn⟩ := List.any_eq_true.mp hf
  simp only [Control.fetch, hc]
  cases hx : m.funs.find? (·.1 = t.fn) with
  | none => exact absurd (List.find?_eq_none.mp hx _ hf) (by simpa using hn)
  | some f => simp [hx]

/-- **A task goes on in the code it began with**, however many versions came since. -/
theorem same_code (h : Reached e) (ht : t ∈ e.control.all) (steps : List Step) (ht' : t' ∈ (e.run steps).control.all)
    (same : t'.id = t.id) : t'.ver = t.ver ∧ t'.fn = t.fn ∧
      ∃ m, (t.ver, m) ∈ e.control.code ∧ (t.ver, m) ∈ (e.run steps).control.code := by
  have known := h.good.1.tasks.known t ht
  rcases (h.after steps).tasks t' ht' with ⟨x, hx, hs⟩ | hn
  · have : x = t := Classical.byContradiction fun hne =>
      (apart_of_mem h.good.1.tasks.apart hx ht hne).1 (hs.1.trans same)
    subst this
    obtain ⟨_, _, m, hm, _⟩ := (h.run steps).good.1.tasks.known t' ht'
    rw [← hs.2.2.2.1] at hm
    refine ⟨hs.2.2.2.1.symm, hs.2.2.2.2.symm, m, ?_, hm⟩
    rcases (h.after steps).code _ hm with hc | hc
    · exact hc
    · obtain ⟨m', hm', _⟩ := known.2.2
      have := h.good.1.codeOld _ hm'
      exact absurd hc (Nat.not_le_of_lt this)
  · exact absurd (same ▸ hn) (Nat.not_le_of_lt known.1)

/-- Two versions that are loaded never see one state with two types. -/
theorem versions_agree (h : Reached e) : e.control.code.Pairwise fun new old => old.2.fits new.2 := h.good.1.agree

/-- No source is fetched twice at once in one scope, and no `single fn` runs twice. -/
theorem one_run (h : Reached e) (ha : a ∈ e.control.all) (hb : b ∈ e.control.all) (one : a.job.key ≠ none)
    (job : a.job.key = b.job.key) (scope : a.scopes = b.scopes) : a = b :=
  Classical.byContradiction fun hne => (apart_of_mem h.good.1.tasks.apart ha hb hne).2.2 one job scope

/-! ## Several things at once -/

/-- **While a part of a task is there, that task waits for its parts**, and it's in the same scopes and version. So it goes on,
or ends, only after all of them. -/
theorem waits_for_parts (h : Reached e) (hx : x ∈ e.control.tasks) (hi : o ∈ x.outers) :
    ∃ t ∈ e.control.tasks, t.id = o ∧ t.wait = .parts ∧ t.ver = x.ver ∧ t.scopes = x.scopes := by
  obtain ⟨t, ht, he⟩ := h.nest.waits.there x hx o hi
  have := h.nest.waits.around x hx t ht (he ▸ hi)
  exact ⟨t, ht, he, this.1, this.2.1, this.2.2.1⟩

/-- **When a task goes on, none of its parts is left.** With `late_answer`, nothing that they asked for comes in later. -/
theorem parts_are_over (h : Reached e) (hr : e.control.running = some t) : ∀ x ∈ e.control.tasks, t.id ∉ x.outers := by
  have hk : ({ e.control with running := none } : Control).with t = e.control := by
    cases hc : e.control
    simp only [hc] at hr
    simp [hr]
  exact no_parts (k := { e.control with running := none }) (show Good _ from hk ▸ h.good.1).tasks h.nest.waits

/-! ## State of other scopes -/

/-- An operation of this task, one of `all`: it changes only what the task may change. What parts changed is passed on inside
an event. -/
def Op.isOf (all : List Task) (t : Task) : Op → Prop
  | .write task _ c _ => task = t.id ∧ ∀ scope name, c = .slot scope name → scope ∈ t.scopes
  | .back task _ => task = t.id
  | .give task to _ => to ≠ t.id ∧ ∃ x ∈ all, ∃ y ∈ all, x.id = task ∧ y.id = to ∧ y.scopes = x.scopes
  | .keep _ => False
  | _ => True

theorem Op.isOf.mono {op : Op} (h : op.isOf a t) (hs : ∀ x ∈ a, x ∈ b) : op.isOf b t := by
  cases op with
  | give =>
    obtain ⟨hn, x, hx, y, hy, h⟩ := h
    exact ⟨hn, x, hs x hx, y, hs y hy, h⟩
  | _ => exact h

/-- The notes of a task are about its own scopes. -/
def NotesOf (t : Task) (m : Mem) : Prop :=
  ∀ n ∈ m.notes, n.task = t.id → ∀ scope name, n.cell = .slot scope name → scope ∈ t.scopes

theorem relink_mem {taken : Note → Bool} {notes : List Note} (h : n ∈ relink taken notes) :
    ∃ x ∈ notes, x.task = n.task ∧ x.cell = n.cell := by
  induction notes with
  | nil => simp [relink] at h
  | cons x rest ih =>
    unfold relink at h
    split at h
    · obtain ⟨y, hy, h⟩ := ih h
      exact ⟨y, by simp [hy], h⟩
    · rcases List.mem_cons.mp h with rfl | h
      · exact ⟨x, by simp, rfl, rfl⟩
      · obtain ⟨y, hy, h⟩ := ih h
        exact ⟨y, by simp [hy], h⟩

/-- What is true of each note stays true if it's true of what is written and passed on. -/
def Op.keeps (P : Nat → Cell → Prop) : Op → Prop
  | .write task _ c _ => P task c
  | .give task to _ => ∀ c, P task c → P to c
  | _ => True

theorem act_notes {P : Nat → Cell → Prop} {m : Mem} {op : Op} (h : ∀ n ∈ m.notes, P n.task n.cell) (ho : op.keeps P) :
    ∀ n ∈ (m.act op).notes, P n.task n.cell := by
  intro n hn
  cases op with
  | write task part c v =>
    simp only [Mem.act, Mem.write] at hn
    split at hn
    · exact h n hn
    · rcases List.mem_cons.mp hn with rfl | hn
      · exact ho
      · exact h n hn
  | make => exact h n hn
  | back task part =>
    obtain ⟨x, hx, ht, hc⟩ := relink_mem hn
    exact ht ▸ hc ▸ h x hx
  | settle task => exact h n (settle_mem hn)
  | give task to part =>
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hn
    rw [Note.give_cell]
    unfold Note.give
    split
    · next he => exact ho _ (he ▸ h x hx)
    · exact h x hx
  | keep q => exact h n (List.mem_filter.mp hn).1

theorem acts_notes {P : Nat → Cell → Prop} {m : Mem} {ops : List Op} (h : ∀ n ∈ m.notes, P n.task n.cell)
    (ho : ∀ op ∈ ops, op.keeps P) : ∀ n ∈ (ops.foldl Mem.act m).notes, P n.task n.cell := by
  induction ops generalizing m with
  | nil => exact h
  | cons op ops ih => exact ih (act_notes h (ho op (by simp))) fun op hop => ho op (by simp [hop])

/-- What a task does leaves the state of other scopes alone. -/
theorem act_other {m : Mem} {op : Op} (hn : NotesOf t m) (ho : op.isOf all t) (other : scope ∉ t.scopes) :
    look (.slot scope name) (m.act op).cells = look (.slot scope name) m.cells ∧ NotesOf t (m.act op) := by
  constructor
  · cases op with
    | write task part c v =>
      simp only [Mem.act, Mem.write, look_put]
      split
      · next hc => exact absurd (ho.2 scope name hc) other
      · rfl
    | make => rfl
    | back task part =>
      simp only [Mem.act, look_back]
      refine under_not fun n hm ht hc => ?_
      simp only [Bool.and_eq_true, decide_eq_true_eq] at ht
      exact other (hn n hm (ht.1.trans ho) scope name hc)
    | settle task => rfl
    | give task to part => rfl
    | keep q => exact ho.elim
  · refine act_notes (P := fun task c => task = t.id → ∀ s x, c = .slot s x → s ∈ t.scopes) hn ?_
    cases op with
    | write task part c v => exact fun _ => ho.2
    | give task to part => exact fun _ _ he => absurd he ho.1
    | _ => trivial

theorem acts_other {m : Mem} {ops : List Op} (hn : NotesOf t m) (ho : ∀ op ∈ ops, op.isOf all t) (other : scope ∉ t.scopes) :
    look (.slot scope name) (ops.foldl Mem.act m).cells = look (.slot scope name) m.cells := by
  induction ops generalizing m with
  | nil => rfl
  | cons op ops ih =>
    have := act_other (name := name) hn (ho op (by simp)) other
    exact (ih this.2 fun op h => ho op (by simp [h])).trans this.1

theorem stop_ops (k : Control) (which : Task → Bool) (all : List Task) (t : Task) :
    ∀ op ∈ (k.stop which).ops, op.isOf all t := by
  intro op h
  obtain ⟨x, _, rfl⟩ := List.mem_map.mp h
  trivial

theorem over_ops {k : Control} {t : Task} (hid : ∀ x ∈ k.tasks, x.id ≠ t.id) (h : Nested k.tasks n) (hr : Runs k.tasks n t) (a : Answer)
    {ops : List Op} (ho : ∀ op ∈ ops, op.isOf (t :: k.tasks) t) (out : Out) :
    ∀ op ∈ (k.over t a ops out).ops, op.isOf (t :: k.tasks) t := by
  unfold Control.over
  split
  · next o hout =>
    have hout := outer_some hout
    intro op hop
    rcases List.mem_append.mp hop with hop | hop
    · exact ho op hop
    · obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hop
      refine ⟨hid o hout.1, x, ?_, o, by simp [hout.1], rfl, rfl, ?_⟩
      · rcases List.mem_cons.mp hx with rfl | hx
        · simp
        · simp [(List.mem_filter.mp hx).1]
      · rcases List.mem_cons.mp hx with rfl | hx
        · exact (hr.around o hout.1 hout.2).2.2.1
        · have hx := List.mem_filter.mp hx
          simp only [Bool.and_eq_true] at hx
          exact (h.around x hx.1 o hout.1 (isIn_iff.mp hx.2.2)).2.2.1
  · intro op hop
    rcases List.mem_append.mp hop with hop | hop
    · exact ho op hop
    · rw [List.mem_singleton.mp hop]; trivial

theorem stopped_ops (k : Control) (t : Task) (all : List Task) (t' : Task) : ∀ op ∈ (endStopped k t).ops, op.isOf all t' := by
  intro op h
  rcases List.mem_cons.mp h with rfl | h
  · trivial
  · exact stop_ops _ _ _ _ op h

theorem pause_ops (k : Control) (t : Task) (outs : List Out) (all : List Task) (t' : Task) :
    ∀ op ∈ (pause k t outs).ops, op.isOf all t' := by
  unfold pause
  split
  · simp
  · exact stopped_ops _ _ _ _

theorem resume_ops {k : Control} {t : Task} (hid : ∀ x ∈ k.tasks, x.id ≠ t.id) (h : Nested k.tasks n) (hr : Runs k.tasks n t) (a : Answer) :
    ∀ op ∈ (resume k t a).ops, op.isOf (t :: k.tasks) t := by
  cases a with
  | ok => simp [resume]
  | failed =>
    simp only [resume]
    split
    · exact over_ops hid h hr _ (by simp [Op.isOf]) _
    · simp
  | undone => exact over_ops hid h hr _ (by simp [Op.isOf]) _
  | bug => exact over_ops hid h hr _ (by simp [Op.isOf]) _

theorem open_ops (k : Control) (chain : List Nat) (kind key : Nat) (all : List Task) (t : Task) :
    ∀ op ∈ (k.openScope chain kind key).ops, op.isOf all t := by
  unfold Control.openScope
  split
  · simp
  · split
    · simp
    · exact stop_ops _ _ _ t

theorem exec_ops {k : Control} {t : Task} (hid : ∀ x ∈ k.tasks, x.id ≠ t.id) (h : Nested k.tasks n) (hr : Runs k.tasks n t) (m : Mem) (i : Ins) :
    ∀ op ∈ (exec k m t i).ops, op.isOf (t :: k.tasks) t := by
  have over (a : Answer) {ops : List Op} (ho : ∀ op ∈ ops, op.isOf (t :: k.tasks) t) (out : Out) := over_ops hid h hr a ho out
  have bug : ∀ op ∈ (endBug k t).ops, op.isOf (t :: k.tasks) t := over _ (by simp [Op.isOf]) _
  cases i with
  | num => simp [exec]
  | add => simp only [exec]; split <;> first | exact bug | simp
  | read => simp only [exec]; split <;> first | exact bug | simp
  | peek => simp only [exec]; split <;> simp
  | write up name a =>
    simp only [exec]
    split
    · next hs =>
      simp only [List.mem_singleton, forall_eq]
      exact ⟨rfl, fun s x hc => by cases hc; exact List.mem_of_getElem? hs⟩
    · exact bug
  | make => simp [exec, Op.isOf]
  | get => simp only [exec]; split <;> first | exact bug | simp
  | set a name r =>
    simp only [exec]
    split
    · simp only [List.mem_singleton, forall_eq]
      exact ⟨rfl, fun s x hc => by cases hc⟩
    · exact bug
  | call => exact pause_ops _ _ _ _ t
  | single =>
    simp only [exec]
    split
    · split <;> exact pause_ops _ _ _ _ t
    · split
      · exact bug
      · exact pause_ops _ _ _ _ t
  | together =>
    simp only [exec]
    split
    · exact bug
    · split
      · exact stopped_ops _ _ _ t
      · exact pause_ops _ _ _ _ t
  | enter => exact open_ops _ _ _ _ _ t
  | exit => exact stop_ops _ _ _ t
  | done a =>
    refine over _ ?_ _
    split
    · next hs =>
      simp only [List.mem_singleton, forall_eq]
      exact ⟨rfl, fun s x hc => by cases hc; simp [hs]⟩
    · simp
  | fail => exact over _ (by simp) _
  | bug => exact bug

/-- What a plan does is done by the task, and then state that no version knows any more may go. -/
def Plan.isOf (p : Plan) (all : List Task) (t : Task) : Prop :=
  ∃ ops, (∀ op ∈ ops, op.isOf all t) ∧ (p.ops = ops ∨ p.ops = ops ++ [.keep p.control.declared])

theorem tidy_isOf {p : Plan} (h : ∀ op ∈ p.ops, op.isOf all t) : p.tidy.isOf all t := by
  unfold Plan.tidy
  split
  · exact ⟨_, h, .inl rfl⟩
  · exact ⟨_, h, .inr rfl⟩

theorem start_ops (k : Control) (scope fn : Nat) (job : Job) (input : Val) : (k.start scope fn job input).ops = [] := by
  unfold Control.start
  split
  · split <;> rfl
  · rfl

/-- A task that isn't there. It stands for steps in which none goes on. -/
def nobody (id : Nat) : Task := { id, job := .event, scopes := [], ver := 0, fn := 0, regs := [] }

theorem plan_isOf (hg : Good k) (hn : Nest k) (m : Mem) (s : Step) (hs : ∀ new now, s ≠ .load new now) (id : Nat) :
    (plan k m s).isOf k.all ((k.acts s).getD (nobody id)) := by
  have none {t : Task} {outs : List Out} : Plan.isOf { control := k, outs } k.all t := ⟨[], by simp, .inl rfl⟩
  have goes {t : Task} (ht : t ∈ k.tasks) (hr : k.running = .none) (hw : t.wait ≠ .parts) (a : Answer) :
      (resume { k with tasks := k.tasks.filter (·.id ≠ t.id) } t a).tidy.isOf k.all t := by
    have h1 := taken_good hg hr ht
    have h2 := taken_nest hn.waits ht hw
    refine tidy_isOf fun op hop => (resume_ops (ids h1.1.tasks) h2.1 h2.2 a op hop).mono fun x hx => ?_
    rcases List.mem_cons.mp hx with rfl | hx
    · exact List.mem_append.mpr (.inr ht)
    · exact List.mem_append.mpr (.inr (List.mem_filter.mp hx).1)
  unfold plan
  split
  · next t hr =>
    split
    · next h =>
      subst h
      simp only [Control.acts, hr, Option.getD_some]
      split
      · have hk : ({ k with running := .none } : Control).with t = k := by cases k; cases hr; rfl
        refine tidy_isOf fun op hop => (exec_ops (k := { k with running := .none }) (ids (show Good _ from hk ▸ hg).tasks) hn.waits (hn.runs t hr) m _ op hop).mono fun x hx => ?_
        simpa [Control.all, hr] using hx
      · exact none
    · exact none
  · next hr =>
    cases s with
    | event => exact ⟨[], by simp, .inl (start_ops ..)⟩
    | wake id =>
      simp only [Control.outside, Control.acts]
      split
      · next hf =>
        split
        · next hw =>
          simp only [hf, Option.getD_some]
          exact goes (List.mem_of_find?_eq_some hf) hr (by simp [hw]) _
        · exact none
      · exact none
    | answer call a =>
      simp only [Control.outside, Control.acts]
      split
      · next hf =>
        have hw := List.find?_some hf
        simp only [decide_eq_true_eq] at hw
        simp only [hf, Option.getD_some]
        exact goes (List.mem_of_find?_eq_some hf) hr (by simp [hw]) _
      · exact none
    | refresh scope name =>
      simp only [Control.outside]
      split
      · split
        · exact none
        · refine tidy_isOf ?_
          simp only [Plan.andThen, start_ops, List.append_nil]
          exact stop_ops _ _ _ _
      · exact ⟨[], by simp, .inl (start_ops ..)⟩
    | leave scope name => exact tidy_isOf ((leave_ops k scope name).1 ▸ stop_ops _ _ _ _)
    | entry scope kind key shown => exact ⟨[], by simp, .inl (entry_tasks k scope kind key shown).2.2.2.2⟩
    | forget => exact tidy_isOf (stop_ops _ _ _ _)
    | load new now => exact absurd rfl (hs new now)
    | go => exact none
    | move => exact none
    | cut => exact none

theorem acts_mem {k : Control} (h : k.acts s = some t) : t ∈ k.all := by
  cases s with
  | go => exact List.mem_append.mpr (.inl (by simp only [Control.acts] at h; simp [h]))
  | wake id => exact List.mem_append.mpr (.inr (List.mem_of_find?_eq_some h))
  | answer call a => exact List.mem_append.mpr (.inr (List.mem_of_find?_eq_some h))
  | _ => cases h

/-- The notes of every task are about its own scopes. -/
def NotesGood (e : Engine) : Prop := ∀ n ∈ e.mem.notes, n.task < e.control.next ∧
  ∀ t ∈ e.control.all, t.id = n.task → ∀ scope name, n.cell = .slot scope name → scope ∈ t.scopes

theorem load_keeps (k : Control) (new : Module) (now : Bool) (P : Nat → Cell → Prop) :
    ∀ op ∈ (k.load new now).tidy.ops, op.keeps P := by
  have tidy (p : Plan) (h : ∀ op ∈ p.ops, op.keeps P) : ∀ op ∈ p.tidy.ops, op.keeps P := by
    unfold Plan.tidy
    split
    · exact h
    · intro op hop
      rcases List.mem_append.mp hop with hop | hop
      · exact h op hop
      · rw [List.mem_singleton.mp hop]; trivial
  apply tidy
  unfold Control.load
  simp only
  split
  · simp
  · intro op hop
    rcases List.mem_append.mp hop with hop | hop
    · obtain ⟨x, _, rfl⟩ := List.mem_map.mp hop
      trivial
    · rw [List.mem_singleton.mp hop]; trivial

theorem step_notes {e : Engine} (hg : Good e.control) (ht : Tidy e.control) (hnest : Nest e.control) (h : NotesGood e) (s : Step) :
    NotesGood (e.step s).1 := by
  have after := (step_good hg ht s).1.2
  -- What was true of an old note stays true.
  have old {n : Note} {cell : Cell} (hc : ∀ scope name, n.cell = .slot scope name ↔ cell = .slot scope name)
      (hl : n.task < e.control.next) (hn : ∀ t ∈ e.control.all, t.id = n.task → ∀ scope name,
        n.cell = .slot scope name → scope ∈ t.scopes) : n.task < (e.step s).1.control.next ∧
      ∀ t ∈ (e.step s).1.control.all, t.id = n.task → ∀ scope name, cell = .slot scope name → scope ∈ t.scopes := by
    refine ⟨Nat.lt_of_lt_of_le hl after.next, fun t ht he scope name hcell => ?_⟩
    rcases after.tasks t ht with ⟨x, hx, hs⟩ | hx
    · rw [← hs.2.2.1]
      exact hn x hx (hs.1.trans he) scope name ((hc _ _).mpr hcell)
    · exact absurd (he ▸ hx) (Nat.not_le_of_lt hl)
  have planned (hstep : (e.step s).1.mem = (plan e.control e.mem s).ops.foldl Mem.act e.mem) : NotesGood (e.step s).1 := by
    let P (task : Nat) (cell : Cell) : Prop := task < e.control.next ∧
      ∀ t ∈ e.control.all, t.id = task → ∀ scope name, cell = .slot scope name → scope ∈ t.scopes
    have same {x y : Task} (hx : x ∈ e.control.all) (hy : y ∈ e.control.all) (he : x.id = y.id) : x = y :=
      Classical.byContradiction fun hne => (apart_of_mem hg.tasks.apart hx hy hne).1 he
    have keeps : ∀ op ∈ (plan e.control e.mem s).ops, op.keeps P := by
      by_cases hs : ∀ new now, s ≠ .load new now
      · intro op hop
        have is (id : Nat) : op.isOf e.control.all ((e.control.acts s).getD (nobody id)) ∨ op.keeps P := by
          obtain ⟨ops, ho, hp⟩ := plan_isOf hg hnest e.mem s hs id
          rcases hp with hp | hp
          · exact .inl (ho op (hp ▸ hop))
          · rw [hp] at hop
            rcases List.mem_append.mp hop with hop | hop
            · exact .inl (ho op hop)
            · rw [List.mem_singleton.mp hop]; exact .inr trivial
        cases op with
        | write task part c v =>
          cases ha : e.control.acts s with
          | none =>
            -- Nobody writes when no task goes on.
            rcases is 0 with h0 | h0
            · rcases is 1 with h1 | h1
              · simp only [ha, Option.getD_none, nobody, Op.isOf] at h0 h1
                omega
              · exact h1
            · exact h0
          | some t =>
            rcases is 0 with hw | hw
            · simp only [ha, Option.getD_some, Op.isOf] at hw
              have hm := acts_mem ha
              exact ⟨hw.1 ▸ (hg.tasks.known t hm).1, fun x hx he => same hx hm (he.trans hw.1) ▸ hw.2⟩
            · exact hw
        | give task to part =>
          rcases is 0 with ⟨_, x, hx, y, hy, hxt, hyt, hs⟩ | hw
          · intro c hc
            refine ⟨hyt ▸ (hg.tasks.known y hy).1, fun z hz he scope name hcell => ?_⟩
            rw [same hz hy (he.trans hyt.symm), hs]
            exact hc.2 x hx hxt scope name hcell
          · exact hw
        | _ => trivial
      · simp only [Classical.not_forall, Classical.not_not] at hs
        obtain ⟨new, now, rfl⟩ := hs
        unfold plan
        split
        · simp
        · exact load_keeps _ _ _ _
    intro n hn
    rw [hstep] at hn
    have := acts_notes (P := P) h keeps n hn
    exact old (fun _ _ => Iff.rfl) this.1 this.2
  cases s with
  | move i j =>
    intro n hn
    simp only [Engine.step] at hn
    split at hn
    · obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hn
      have := h x hx
      exact old (n := x) (fun _ _ => by cases hc : x.cell <;> simp [Note.move, Cell.move, hc]) this.1 this.2
    · exact old (fun _ _ => Iff.rfl) (h n hn).1 (h n hn).2
  | cut i =>
    intro n hn
    have hn : n ∈ e.mem.notes := by
      simp only [Engine.step] at hn
      split at hn <;> exact hn
    exact old (fun _ _ => Iff.rfl) (h n hn).1 (h n hn).2
  | _ => exact planned rfl

theorem Reached.notes (h : Reached e) : NotesGood e := by
  obtain ⟨m, steps, rfl⟩ := h
  have h := begin_good m
  have hnest := begin_nest m
  have hn : NotesGood (Engine.begin m) := by simp [NotesGood, Engine.begin]
  generalize Engine.begin m = e at *
  induction steps generalizing e with
  | nil => exact hn
  | cons s rest ih =>
    have hs := step_good h.1 h.2 s
    exact ih _ ⟨hs.1.1, hs.2⟩ (step_nest h.1 hnest s) (step_notes h.1 h.2 hnest hn s)

/-- **A step changes state only in the scopes of the task that goes on in it.** Elsewhere a value stays, or its scope or
the last version that knew it is gone. A new version may also start state again, which `load` says itself. -/
theorem changes_own (h : Reached e) (s : Step) (load : ∀ new now, s ≠ .load new now) (moves : ∀ i j, s ≠ .move i j)
    (other : ∀ t, e.control.acts s = some t → scope ∉ t.scopes) :
    look (.slot scope name) (e.step s).1.mem.cells = look (.slot scope name) e.mem.cells ∨
      (e.step s).1.control.declared scope name = false ∧ look (.slot scope name) (e.step s).1.mem.cells = .num 0 := by
  have planned (hm : (e.step s).1.mem = (plan e.control e.mem s).ops.foldl Mem.act e.mem)
      (hc : (e.step s).1.control = (plan e.control e.mem s).control) :
      look (.slot scope name) (e.step s).1.mem.cells = look (.slot scope name) e.mem.cells ∨
      (e.step s).1.control.declared scope name = false ∧ look (.slot scope name) (e.step s).1.mem.cells = .num 0 := by
    rw [hm, hc]
    obtain ⟨ops, ho, hp⟩ := plan_isOf h.good.1 h.nest e.mem s load e.control.next
    have notes : NotesOf ((e.control.acts s).getD (nobody e.control.next)) e.mem := by
      intro n hn ht
      cases ha : e.control.acts s with
      | none =>
        simp only [ha, Option.getD_none, nobody] at ht
        exact absurd (h.notes n hn).1 (by omega)
      | some t =>
        simp only [ha, Option.getD_some] at ht ⊢
        exact (h.notes n hn).2 t (acts_mem ha) ht.symm
    have free : scope ∉ ((e.control.acts s).getD (nobody e.control.next)).scopes := by
      cases ha : e.control.acts s with
      | none => simp [nobody]
      | some t => exact other t ha
    have same := acts_other (name := name) notes ho free
    rcases hp with hp | hp
    · exact .inl (hp ▸ same)
    · rw [hp, List.foldl_append]
      show look _ (List.filter _ _) = _ ∨ _ ∧ look _ (List.filter _ _) = _
      rw [look_filter (keep := Cell.kept (plan e.control e.mem s).control.declared)]
      cases hd : (plan e.control e.mem s).control.declared scope name with
      | true => simp only [Cell.kept, hd, ite_true]; exact .inl same
      | false => simp [Cell.kept, hd]
  cases s with
  | move i j => exact absurd rfl (moves i j)
  | cut n =>
    simp only [Engine.step]
    split
    · left
      show look _ (List.filter _ _) = _
      rw [look_filter]
      rfl
    · exact .inl rfl
  | _ => exact planned rfl rfl

/-- **What a task does depends only on its own scopes, on sources with inputs right inside them, and on records.** The state
of any other scope could be anything. -/
theorem reads_own (k : Control) (t : Task) (i : Ins) (m m' : Mem) (rows : m.rows = m'.rows)
    (records : ∀ r name, look (.field r name) m.cells = look (.field r name) m'.cells)
    (own : ∀ scope ∈ t.scopes, ∀ name, look (.slot scope name) m.cells = look (.slot scope name) m'.cells)
    (inside : ∀ s ∈ k.scopes, ∀ up, s.chain.drop 1 = t.scopes.drop up → ∀ name,
      look (.slot s.num name) m.cells = look (.slot s.num name) m'.cells) :
    exec k m t i = exec k m' t i := by
  cases i with
  | read r up name =>
    simp only [exec]
    split
    · next hs => rw [own _ (List.mem_of_getElem? hs)]
    · rfl
  | peek r up kind key name =>
    simp only [exec]
    split
    · next s hf =>
      have hs := List.find?_some hf
      simp only [Scope.isIn, Bool.and_eq_true, decide_eq_true_eq] at hs
      rw [inside s (List.mem_of_find?_eq_some hf) up hs.1.2.2]
    · rfl
  | get r a name =>
    simp only [exec]
    split
    · rw [records]
    · rfl
  | make r => simp only [exec, rows]
  | _ => rfl

end Drip.Live
