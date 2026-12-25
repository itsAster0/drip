import Drip.Live

/-! What stays true of the engine, whatever happens in whatever order.

`Good` holds between any two steps. `After` says what a step can do to the tasks, calls, code and scopes that were there:
nothing old comes back. -/

namespace Drip.Live

/-! ## What is true -/

/-- Two tasks never share a number, a call or a run. -/
def Apart (a b : Task) : Prop :=
  a.id ≠ b.id ∧ (∀ c, a.wait = .call c → b.wait ≠ .call c) ∧
  (a.job.key ≠ none → a.job.key = b.job.key → a.scopes ≠ b.scopes)

/-- Its numbers are used up, and the code that it began in is there. -/
def Known (next : Nat) (code : List (Nat × Module)) (t : Task) : Prop :=
  t.id < next ∧ (∀ c, t.wait = .call c → c < next) ∧ ∃ m, (t.ver, m) ∈ code ∧ m.funs.any (·.1 = t.fn)

structure TasksGood (next : Nat) (code : List (Nat × Module)) (tasks : List Task) : Prop where
  known : ∀ t ∈ tasks, Known next code t
  apart : tasks.Pairwise Apart

/-- Not two open ones for the same key in the same place -/
def Differ (a b : Scope) : Prop :=
  a.live = true → b.live = true → ¬(a.kind = b.kind ∧ a.chain.drop 1 = b.chain.drop 1 ∧ a.key = b.key)

structure Good (k : Control) : Prop where
  tasks : TasksGood k.next k.code k.all
  live : ∀ t ∈ k.tasks, ∀ n ∈ t.scopes, k.isLive n
  codeNums : k.code.Pairwise (·.1 ≠ ·.1)
  codeOld : ∀ c ∈ k.code, c.1 < k.next
  agree : k.code.Pairwise fun new old => old.2.fits new.2
  scopesOld : ∀ s ∈ k.scopes, s.num < k.next
  scopesChain : ∀ s ∈ k.scopes, s.chain.head? = some s.num
  scopesNums : k.scopes.Pairwise (·.num ≠ ·.num)
  scopesDown : ∀ s ∈ k.scopes, ∀ n ∈ s.chain.drop 1, n < s.num
  scopesOne : k.scopes.Pairwise Differ

/-- The same task, somewhat later -/
def Same (a b : Task) : Prop :=
  a.id = b.id ∧ a.job.key = b.job.key ∧ a.scopes = b.scopes ∧ a.ver = b.ver ∧ a.fn = b.fn

structure After (k k' : Control) : Prop where
  next : k.next ≤ k'.next
  tasks : ∀ t' ∈ k'.all, (∃ t ∈ k.all, Same t t') ∨ k.next ≤ t'.id
  calls : ∀ t' ∈ k'.tasks, ∀ c, t'.wait = .call c → (∃ t ∈ k.tasks, t.wait = .call c ∧ Same t t') ∨ k.next ≤ c
  code : ∀ c ∈ k'.code, c ∈ k.code ∨ k.next ≤ c.1
  live : ∀ n, k'.isLive n → k.isLive n ∨ k.next ≤ n

variable {k : Control} {t t' new : Task}

/-- What has to run after a task doesn't matter here. -/
theorem Good.known (h : Good k) {k' : Control} (hn : k'.next = k.next) (hc : k'.code = k.code) (hs : k'.scopes = k.scopes)
    (ht : k'.tasks = k.tasks) (hr : k'.running = k.running) : Good k' := by
  cases k; cases k'
  cases hn; cases hc; cases hs; cases ht; cases hr
  exact ⟨h.tasks, h.live, h.codeNums, h.codeOld, h.agree, h.scopesOld, h.scopesChain, h.scopesNums, h.scopesDown, h.scopesOne⟩

theorem Same.rfl : Same t t := ⟨Eq.refl _, Eq.refl _, Eq.refl _, Eq.refl _, Eq.refl _⟩

theorem Same.trans (h : Same a b) (h' : Same b c) : Same a c := by
  obtain ⟨h1, h2, h3, h4, h5⟩ := h
  obtain ⟨g1, g2, g3, g4, g5⟩ := h'
  exact ⟨h1.trans g1, h2.trans g2, h3.trans g3, h4.trans g4, h5.trans g5⟩

theorem After.rfl : After k k :=
  ⟨Nat.le_refl _, fun t ht => .inl ⟨t, ht, .rfl⟩, fun t ht _ hc => .inl ⟨t, ht, hc, .rfl⟩, fun _ h => .inl h, fun _ h => .inl h⟩

theorem After.trans (h : After a b) (h' : After b c) : After a c := by
  have hn := h.next
  refine ⟨Nat.le_trans h.next h'.next, ?_, ?_, ?_, ?_⟩
  · intro t ht
    rcases h'.tasks t ht with ⟨x, hx, hs⟩ | hx
    · rcases h.tasks x hx with ⟨y, hy, hs'⟩ | hy
      · exact .inl ⟨y, hy, hs'.trans hs⟩
      · exact .inr (hs.1 ▸ hy)
    · exact .inr (Nat.le_trans hn hx)
  · intro t ht n hc
    rcases h'.calls t ht n hc with ⟨x, hx, hw, hs⟩ | hx
    · rcases h.calls x hx n hw with ⟨y, hy, hw', hs'⟩ | hy
      · exact .inl ⟨y, hy, hw', hs'.trans hs⟩
      · exact .inr hy
    · exact .inr (Nat.le_trans hn hx)
  · intro x hx
    rcases h'.code x hx with hx | hx
    · exact h.code x hx
    · exact .inr (Nat.le_trans hn hx)
  · intro n hl
    rcases h'.live n hl with hl | hl
    · exact h.live n hl
    · exact .inr (Nat.le_trans hn hl)

theorem Apart.symm (h : Apart a b) : Apart b a :=
  ⟨Ne.symm h.1, fun c hb ha => h.2.1 c ha hb, fun hn he hs => h.2.2 (he ▸ hn) he.symm hs.symm⟩

theorem apart_of_mem {l : List Task} (h : l.Pairwise Apart) (ha : a ∈ l) (hb : b ∈ l) (hne : a ≠ b) : Apart a b := by
  induction h with
  | nil => simp at ha
  | cons hx _ ih =>
    rcases List.mem_cons.mp ha with rfl | ha' <;> rcases List.mem_cons.mp hb with rfl | hb'
    · exact absurd rfl hne
    · exact hx _ hb'
    · exact (hx _ ha').symm
    · exact ih ha' hb'

/-! ## Tasks that only lose -/

/-- `b` is the same task, and waits for no other call. -/
def From (a b : Task) : Prop := Same a b ∧ ∀ c, b.wait = .call c → a.wait = .call c

theorem Apart.from (h : Apart a b) (ha : From a a') (hb : From b b') : Apart a' b' := by
  obtain ⟨⟨h1, h2, h3, _⟩, h4⟩ := ha
  obtain ⟨⟨g1, g2, g3, _⟩, g4⟩ := hb
  refine ⟨h1 ▸ g1 ▸ h.1, fun c hc hc' => h.2.1 c (h4 c hc) (g4 c hc'), ?_⟩
  rw [← h2, ← g2, ← h3, ← g3]
  exact h.2.2

theorem Known.from (h : Known n code a) (ha : From a a') : Known n code a' := by
  obtain ⟨⟨h1, _, _, h2, h3⟩, h4⟩ := ha
  unfold Known at *
  rw [← h1, ← h2, ← h3]
  exact ⟨h.1, fun c hc => h.2.1 c (h4 c hc), h.2.2⟩

theorem Known.mono (h : Known n code a) (hn : n ≤ n') : Known n' code a :=
  ⟨Nat.lt_of_lt_of_le h.1 hn, fun c hc => Nat.lt_of_lt_of_le (h.2.1 c hc) hn, h.2.2⟩

theorem TasksGood.mono (h : TasksGood n code l) (hn : n ≤ n') : TasksGood n' code l :=
  ⟨fun t ht => (h.known t ht).mono hn, h.apart⟩

theorem TasksGood.sub (h : TasksGood n code l) (hs : l'.Sublist l) : TasksGood n code l' :=
  ⟨fun t ht => h.known t (hs.subset ht), h.apart.sublist hs⟩

theorem TasksGood.map (h : TasksGood n code l) (f : Task → Task) (hf : ∀ t, From t (f t)) : TasksGood n code (l.map f) := by
  constructor
  · intro t ht
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
    exact (h.known x hx).from (hf x)
  · exact List.pairwise_map.mpr (h.apart.imp fun hab => hab.from (hf _) (hf _))

theorem TasksGood.cons (h : TasksGood n code l) (ht : Known n code t) (ha : ∀ x ∈ l, Apart t x) : TasksGood n code (t :: l) :=
  ⟨fun x hx => by
    rcases List.mem_cons.mp hx with rfl | hx
    · exact ht
    · exact h.known x hx, List.pairwise_cons.mpr ⟨ha, h.apart⟩⟩

theorem TasksGood.last (h : TasksGood n code (t :: l)) : TasksGood n code (l ++ [t]) := by
  have hp := List.pairwise_cons.mp h.apart
  refine ⟨fun x hx => h.known x ?_, ?_⟩
  · simp only [List.mem_append, List.mem_singleton] at hx
    simp [Or.comm.mp hx]
  · rw [List.pairwise_append]
    refine ⟨hp.2, by simp, ?_⟩
    intro a ha b hb
    simp only [List.mem_singleton] at hb
    exact hb ▸ (hp.1 a ha).symm

theorem free_from (over : List Nat) (a : Answer) (t : Task) : From t (t.free over a) := by
  unfold Task.free
  split
  · split
    · exact ⟨.rfl, by simp⟩
    · exact ⟨.rfl, fun _ h => h⟩
  · split
    · exact ⟨.rfl, by simp⟩
    · exact ⟨.rfl, fun _ h => h⟩
  · exact ⟨.rfl, fun _ h => h⟩

/-! ## The pieces of a step -/

theorem hears_from (o place : Nat) (left : Bool) (a : Answer) (t : Task) : From t (t.hears o place left a) := by
  unfold Task.hears
  split
  · split
    · refine ⟨.rfl, fun c hc => ?_⟩
      cases left <;> simp at hc
      exact hc
    · exact ⟨.rfl, by simp⟩
  · exact ⟨.rfl, fun _ h => h⟩

theorem From.trans (h : From a b) (h' : From b c) : From a c := ⟨h.1.trans h'.1, fun n hn => h.2 n (h'.2 n hn)⟩

/-- What `stop` does to the tasks -/
theorem stop_tasks (k : Control) (which : Task → Bool) : ∃ (f : Task → Task) (q : Task → Bool), (∀ t, From t (f t)) ∧
    (∀ t ∈ k.tasks, q t = true → which t = false) ∧
    (k.stop which).control = { k with tasks := (k.tasks.filter q).map f } := by
  refine ⟨_, (!k.whole which ·), free_from _ _, fun t ht hq => ?_, rfl⟩
  cases hw : which t with
  | false => rfl
  | true =>
    have : k.whole which t = true := List.any_eq_true.mpr ⟨t, ht, by simp [hw]⟩
    simp [this] at hq

theorem stop_sub (k : Control) (q : Task → Bool) : (k.running.toList ++ k.tasks.filter q).Sublist k.all :=
  List.Sublist.append (List.Sublist.refl _) List.filter_sublist

theorem all_map (run : Option Task) (l : List Task) (f : Task → Task) (hf : ∀ t, From t (f t))
    (h : TasksGood n code (run.toList ++ l)) : TasksGood n code (run.toList ++ l.map f) := by
  cases run with
  | none => exact h.map f hf
  | some t =>
    have hp := List.pairwise_cons.mp h.apart
    have hl : TasksGood n code l := ⟨fun x hx => h.known x (by simp [hx]), hp.2⟩
    refine (hl.map f hf).cons (h.known t (by simp)) ?_
    intro x hx
    obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
    exact (hp.1 y hy).from ⟨.rfl, fun _ h => h⟩ (hf y)

theorem stop_good (h : Good k) (which : Task → Bool) : Good (k.stop which).control ∧ After k (k.stop which).control := by
  obtain ⟨f, q, hf, _, he⟩ := stop_tasks k which
  rw [he]
  constructor
  · refine { h with tasks := ?_, live := ?_ }
    · exact all_map k.running _ f hf (h.tasks.sub (stop_sub k q))
    · intro t ht n hn
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
      exact h.live x (List.mem_filter.mp hx).1 n ((hf x).1.2.2.1 ▸ hn)
  · refine ⟨Nat.le_refl _, ?_, ?_, fun _ h => .inl h, fun _ h => .inl h⟩
    · intro t ht
      rcases List.mem_append.mp ht with ht | ht
      · exact .inl ⟨t, List.mem_append.mpr (.inl ht), .rfl⟩
      · obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
        exact .inl ⟨x, List.mem_append.mpr (.inr (List.mem_filter.mp hx).1), (hf x).1⟩
    · intro t ht c hc
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
      exact .inl ⟨x, (List.mem_filter.mp hx).1, (hf x).2 c hc, (hf x).1⟩

/-- `k` with `t` running -/
abbrev Control.with (k : Control) (t : Task) : Control := { k with running := some t }

/-- The running task is gone, and maybe some that waited. -/
theorem fewer_good (h : Good (k.with t)) (q : Task → Bool) (f : Task → Task) (hf : ∀ t, From t (f t)) :
    Good { k with running := none, tasks := (k.tasks.filter q).map f } ∧
      After (k.with t) { k with running := none, tasks := (k.tasks.filter q).map f } := by
  constructor
  · refine { h with tasks := ?_, live := ?_ }
    · exact (h.tasks.sub (l' := k.tasks.filter q) (List.filter_sublist.trans (List.sublist_cons_self _ _))).map _ hf
    · intro x hx n hn
      obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
      exact h.live y (List.mem_filter.mp hy).1 n ((hf y).1.2.2.1 ▸ hn)
  · refine ⟨Nat.le_refl _, ?_, ?_, fun _ h => .inl h, fun _ h => .inl h⟩
    · intro x hx
      obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
      exact .inl ⟨y, List.mem_cons_of_mem _ (List.mem_filter.mp hy).1, (hf y).1⟩
    · intro x hx c hc
      obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
      exact .inl ⟨y, (List.mem_filter.mp hy).1, (hf y).2 c hc, (hf y).1⟩

/-- What `over` does to the tasks -/
theorem over_tasks (k : Control) (t : Task) (a : Answer) (ops : List Op) (out : Out) : ∃ (f : Task → Task) (q : Task → Bool),
    (∀ t, From t (f t)) ∧ (k.over t a ops out).control = { k with running := none, tasks := (k.tasks.filter q).map f } := by
  unfold Control.over
  split
  · exact ⟨_, _, hears_from _ _ _ _, rfl⟩
  · exact ⟨_, fun _ => true, free_from _ _, by rw [List.filter_eq_self.mpr fun _ _ => rfl]⟩

theorem over_good (h : Good (k.with t)) (a : Answer) (ops : List Op) (out : Out) :
    Good (k.over t a ops out).control ∧ After (k.with t) (k.over t a ops out).control := by
  obtain ⟨f, q, hf, he⟩ := over_tasks k t a ops out
  exact he ▸ fewer_good h q f hf

theorem stopped_tasks (k : Control) (t : Task) : ∃ (f : Task → Task) (q : Task → Bool),
    (∀ t, From t (f t)) ∧ (endStopped k t).control = { k with running := none, tasks := (k.tasks.filter q).map f } := by
  obtain ⟨f, q, hf, _, he⟩ := stop_tasks { k with running := none } (·.root = t.root)
  refine ⟨_, q, fun x => (hf x).trans (free_from [t.id] .bug (f x)), ?_⟩
  unfold endStopped
  simp only [he, List.map_map]
  rfl

theorem stopped_good (h : Good (k.with t)) : Good (endStopped k t).control ∧ After (k.with t) (endStopped k t).control := by
  obtain ⟨f, q, hf, he⟩ := stopped_tasks k t
  exact he ▸ fewer_good h q f hf

theorem canWait_live (h : k.canWait t = true) : ∀ n ∈ t.scopes, k.isLive n := by
  simp only [Control.canWait, Bool.and_eq_true] at h
  exact List.all_eq_true.mp h.1

/-- The running task went on, without a new call. -/
theorem same_good (h : Good (k.with t)) (hf : From t t') : Good (k.with t') ∧ After (k.with t) (k.with t') := by
  constructor
  · refine { h with tasks := ?_ }
    have hp := List.pairwise_cons.mp h.tasks.apart
    exact (h.tasks.sub (l' := k.tasks) (List.sublist_cons_self _ _)).cons ((h.tasks.known t (by simp [Control.all])).from hf)
      fun x hx => (hp.1 x hx).from hf ⟨.rfl, fun _ h => h⟩
  · refine ⟨Nat.le_refl _, ?_, fun x hx c hc => .inl ⟨x, hx, hc, .rfl⟩, fun _ h => .inl h, fun _ h => .inl h⟩
    intro x hx
    rcases List.mem_cons.mp hx with rfl | hx
    · exact .inl ⟨t, List.mem_cons_self, hf.1⟩
    · exact .inl ⟨x, List.mem_cons_of_mem _ hx, .rfl⟩

/-- Taking a number that nobody uses -/
theorem next_good (h : Good k) (hn : k.next ≤ n) : Good { k with next := n } ∧ After k { k with next := n } := by
  constructor
  · exact { h with
      tasks := h.tasks.mono hn
      codeOld := fun c hc => Nat.lt_of_lt_of_le (h.codeOld c hc) hn
      scopesOld := fun s hs => Nat.lt_of_lt_of_le (h.scopesOld s hs) hn }
  · exact ⟨hn, fun t ht => .inl ⟨t, ht, .rfl⟩, fun t ht _ hc => .inl ⟨t, ht, hc, .rfl⟩, fun _ h => .inl h, fun _ h => .inl h⟩

theorem pause_good (h : Good (k.with t)) (hold : ∀ c, t.wait ≠ .call c) (outs : List Out) :
    Good (pause k t outs).control ∧ After (k.with t) (pause k t outs).control := by
  unfold pause
  split
  · next hl =>
    have hf : From t { t with part := t.part + 1 } := ⟨.rfl, fun _ h => h⟩
    have h' := same_good h hf
    constructor
    · refine { h'.1 with tasks := h'.1.tasks.last, live := ?_ }
      intro x hx n hn
      rcases List.mem_append.mp hx with hx | hx
      · exact h.live x hx n hn
      · simp only [List.mem_singleton] at hx
        subst hx
        exact canWait_live hl n hn
    · refine ⟨Nat.le_refl _, ?_, ?_, fun _ h => .inl h, fun _ h => .inl h⟩
      · intro x (hx : x ∈ k.tasks ++ [_])
        rcases List.mem_append.mp hx with hx | hx
        · exact .inl ⟨x, List.mem_cons_of_mem _ hx, .rfl⟩
        · simp only [List.mem_singleton] at hx
          exact .inl ⟨t, List.mem_cons_self, hx ▸ hf.1⟩
      · intro x hx c hc
        rcases List.mem_append.mp hx with hx | hx
        · exact .inl ⟨x, hx, hc, .rfl⟩
        · simp only [List.mem_singleton] at hx
          subst hx
          exact absurd hc (hold c)
  · exact stopped_good h

/-- Pausing with a new call -/
theorem call_good (h : Good (k.with t)) (outs : List Out) (hw : From { t with wait := .got .bug } { t' with wait := .got .bug })
    (ht : t'.wait = .call k.next) :
    Good (pause { k with next := k.next + 1 } t' outs).control ∧
      After (k.with t) (pause { k with next := k.next + 1 } t' outs).control := by
  have hs : Same t t' := hw.1
  have known := h.tasks.known t (by simp [Control.all])
  have hp := List.pairwise_cons.mp h.tasks.apart
  have hk : TasksGood (k.next + 1) k.code (t' :: k.tasks) := by
    refine ((h.tasks.sub (l' := k.tasks) (List.sublist_cons_self _ _)).mono (Nat.le_succ _)).cons ?_ ?_
    · refine ⟨hs.1 ▸ Nat.lt_succ_of_lt known.1, fun c hc => ?_, hs.2.2.2.1 ▸ hs.2.2.2.2 ▸ known.2.2⟩
      rw [ht] at hc
      cases hc
      exact Nat.lt_succ_self _
    · intro x hx
      have ha := hp.1 x hx
      refine ⟨hs.1 ▸ ha.1, fun c hc hxc => ?_, hs.2.1 ▸ hs.2.2.1 ▸ ha.2.2⟩
      rw [ht] at hc
      cases hc
      exact Nat.lt_irrefl _ ((h.tasks.known x (List.mem_cons_of_mem _ hx)).2.1 _ hxc)
  have hn := next_good (n := k.next + 1) h (Nat.le_succ _)
  have hg : Good (({ k with next := k.next + 1 } : Control).with t') := { hn.1 with tasks := hk }
  unfold pause
  split
  · next hl =>
    have hg := (same_good hg (t' := { t' with part := t'.part + 1 }) ⟨.rfl, fun _ h => h⟩).1
    constructor
    · refine { hg with tasks := hg.tasks.last, live := ?_ }
      intro x hx n hn
      rcases List.mem_append.mp hx with hx | hx
      · exact h.live x hx n hn
      · simp only [List.mem_singleton] at hx
        subst hx
        exact canWait_live hl n hn
    · refine ⟨Nat.le_succ _, ?_, ?_, fun _ h => .inl h, fun _ h => .inl h⟩
      · intro x (hx : x ∈ k.tasks ++ [_])
        rcases List.mem_append.mp hx with hx | hx
        · exact .inl ⟨x, List.mem_cons_of_mem _ hx, .rfl⟩
        · simp only [List.mem_singleton] at hx
          exact .inl ⟨t, List.mem_cons_self, hx ▸ hs⟩
      · intro x hx c hc
        rcases List.mem_append.mp hx with hx | hx
        · exact .inl ⟨x, hx, hc, .rfl⟩
        · simp only [List.mem_singleton] at hx
          subst hx
          rw [show ({ t' with part := t'.part + 1 } : Task).wait = t'.wait from rfl, ht] at hc
          cases hc
          exact .inr (Nat.le_refl _)
  · have ho := stopped_good hg
    refine ⟨ho.1, ?_⟩
    have : After (k.with t) (({ k with next := k.next + 1 } : Control).with t') := by
      refine ⟨Nat.le_succ _, ?_, fun x hx c hc => .inl ⟨x, hx, hc, .rfl⟩, fun _ h => .inl h, fun _ h => .inl h⟩
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact .inl ⟨t, List.mem_cons_self, hs⟩
      · exact .inl ⟨x, List.mem_cons_of_mem _ hx, .rfl⟩
    exact this.trans ho.2

/-- A new task, with a number of its own and a run that nobody else has -/
theorem add_good (h : Good (k.with t)) (hid : new.id = k.next) (hw : ∀ c, new.wait ≠ .call c)
    (hv : ∃ m, (new.ver, m) ∈ k.code ∧ m.funs.any (·.1 = new.fn)) (hl : ∀ n ∈ new.scopes, k.isLive n)
    (hr : ∀ x ∈ t :: k.tasks, new.job.key ≠ none → new.job.key = x.job.key → new.scopes ≠ x.scopes) :
    Good (({ k with next := k.next + 1, tasks := k.tasks ++ [new] } : Control).with t) ∧
      After (k.with t) (({ k with next := k.next + 1, tasks := k.tasks ++ [new] } : Control).with t) := by
  have hn := next_good (n := k.next + 1) h (Nat.le_succ _)
  constructor
  · refine { hn.1 with tasks := ?_, live := ?_ }
    · refine TasksGood.last (l := t :: k.tasks) (hn.1.tasks.cons ?_ ?_)
      · exact ⟨hid ▸ Nat.lt_succ_self _, fun c hc => absurd hc (hw c), hv⟩
      · intro x hx
        refine ⟨fun he => ?_, fun c hc => absurd hc (hw c), hr x hx⟩
        have := (h.tasks.known x hx).1
        rw [← he, hid] at this
        exact Nat.lt_irrefl _ this
    · intro x hx n hn
      rcases List.mem_append.mp hx with hx | hx
      · exact h.live x hx n hn
      · simp only [List.mem_singleton] at hx
        exact hl n (hx ▸ hn)
  · refine ⟨Nat.le_succ _, ?_, ?_, fun _ h => .inl h, fun _ h => .inl h⟩
    · intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact .inl ⟨x, List.mem_cons_self, .rfl⟩
      · have hx : x ∈ k.tasks ++ [new] := hx
        rcases List.mem_append.mp hx with hx | hx
        · exact .inl ⟨x, List.mem_cons_of_mem _ hx, .rfl⟩
        · simp only [List.mem_singleton] at hx
          exact .inr (hx ▸ hid ▸ Nat.le_refl _)
    · intro x hx c hc
      rcases List.mem_append.mp hx with hx | hx
      · exact .inl ⟨x, hx, hc, .rfl⟩
      · simp only [List.mem_singleton] at hx
        exact absurd hc (hx ▸ hw c)

/-! ## Scopes -/

theorem isLive_iff {k : Control} : k.isLive n ↔ ∃ s ∈ k.scopes, s.num = n ∧ s.live = true := by
  simp [Control.isLive]

theorem shut_good (h : Good k) (which : Scope → Bool) : Good (k.shut which).control ∧ After k (k.shut which).control := by
  unfold Control.shut Control.closing
  simp only
  generalize (k.scopes.filter fun s => s.live && which s).map (·.num) = gone
  let close (s : Scope) : Scope := if s.chain.any (· ∈ gone) then { s with live := false } else s
  have num (s : Scope) : (close s).num = s.num := by unfold close; split <;> rfl
  have chain (s : Scope) : (close s).chain = s.chain := by unfold close; split <;> rfl
  have live (s : Scope) : (close s).live = true → s.live = true := by unfold close; split <;> simp
  have kind (s : Scope) : (close s).kind = s.kind := by unfold close; split <;> rfl
  have key (s : Scope) : (close s).key = s.key := by unfold close; split <;> rfl
  let k1 : Control := { k with scopes := k.scopes.map close }
  show Good (k1.stop fun t => !t.scopes.all k1.isLive).control ∧ After k (k1.stop fun t => !t.scopes.all k1.isLive).control
  obtain ⟨f, q, hf, hq, he⟩ := stop_tasks k1 fun t => !t.scopes.all k1.isLive
  rw [he]
  constructor
  · refine ⟨?_, ?_, h.codeNums, h.codeOld, h.agree, ?_, ?_, ?_, ?_, ?_⟩
    · exact all_map k.running _ f hf (h.tasks.sub (stop_sub k _))
    · intro t ht n hn
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
      have hx := hq x (List.mem_filter.mp hx).1 (List.mem_filter.mp hx).2
      rw [Bool.not_eq_eq_eq_not, Bool.not_false, List.all_eq_true] at hx
      exact hx n ((hf x).1.2.2.1 ▸ hn)
    · intro s hs
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hs
      rw [num]
      exact h.scopesOld x hx
    · intro s hs
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hs
      rw [num, chain]
      exact h.scopesChain x hx
    · exact List.pairwise_map.mpr (h.scopesNums.imp fun hab => by rwa [num, num])
    · intro s hs
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hs
      rw [num, chain]
      exact h.scopesDown x hx
    · refine List.pairwise_map.mpr (h.scopesOne.imp fun hab ha hb => ?_)
      rw [kind, kind, chain, chain, key, key]
      exact hab (live _ ha) (live _ hb)
  · refine ⟨Nat.le_refl _, ?_, ?_, fun _ h => .inl h, ?_⟩
    · intro t ht
      rcases List.mem_append.mp ht with ht | ht
      · exact .inl ⟨t, List.mem_append.mpr (.inl ht), .rfl⟩
      · obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
        exact .inl ⟨x, List.mem_append.mpr (.inr (List.mem_filter.mp hx).1), (hf x).1⟩
    · intro t ht c hc
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
      exact .inl ⟨x, (List.mem_filter.mp hx).1, (hf x).2 c hc, (hf x).1⟩
    · intro n hn
      obtain ⟨s, hs, hsn, hsl⟩ := isLive_iff.mp hn
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hs
      exact .inl (isLive_iff.mpr ⟨x, hx, num x ▸ hsn, live x hsl⟩)

/-- One more scope inside open ones, for a key that isn't open there -/
theorem grow_good (h : Good k) {chain : List Nat} {kind key : Nat} {stay : Stay} (hc : ∀ n ∈ chain, n < k.next)
    (hone : ∀ s ∈ k.scopes, s.live = true → ¬(s.kind = kind ∧ s.chain.drop 1 = chain ∧ s.key = key)) :
    let k' : Control := { k with
      next := k.next + 1
      scopes := k.scopes ++ [{ num := k.next, kind, key, chain := k.next :: chain, stay }] }
    Good k' ∧ After k k' := by
  intro k'
  have hn := next_good (n := k.next + 1) h (Nat.le_succ _)
  constructor
  · refine ⟨hn.1.tasks, fun t ht n hl => ?_, hn.1.codeNums, hn.1.codeOld, hn.1.agree, ?_, ?_, ?_, ?_, ?_⟩
    · obtain ⟨s, hs, h⟩ := isLive_iff.mp (h.live t ht n hl)
      exact isLive_iff.mpr ⟨s, List.mem_append.mpr (.inl hs), h⟩
    · intro s hs
      rcases List.mem_append.mp hs with hs | hs
      · exact hn.1.scopesOld s hs
      · rw [List.mem_singleton.mp hs]; exact Nat.lt_succ_self _
    · intro s hs
      rcases List.mem_append.mp hs with hs | hs
      · exact h.scopesChain s hs
      · rw [List.mem_singleton.mp hs]; rfl
    · refine List.pairwise_append.mpr ⟨h.scopesNums, by simp, fun a ha b hb => ?_⟩
      rw [List.mem_singleton.mp hb]
      exact Nat.ne_of_lt (h.scopesOld a ha)
    · intro s hs
      rcases List.mem_append.mp hs with hs | hs
      · exact h.scopesDown s hs
      · rw [List.mem_singleton.mp hs]; exact hc
    · refine List.pairwise_append.mpr ⟨h.scopesOne, by simp, fun a ha b hb hl _ => ?_⟩
      rw [List.mem_singleton.mp hb]
      exact hone a ha hl
  · refine ⟨Nat.le_succ _, hn.2.tasks, hn.2.calls, hn.2.code, fun n hl => ?_⟩
    obtain ⟨s, hs, hsn, hsl⟩ := isLive_iff.mp hl
    rcases List.mem_append.mp hs with hs | hs
    · exact .inl (isLive_iff.mpr ⟨s, hs, hsn, hsl⟩)
    · rw [List.mem_singleton.mp hs] at hsn
      exact .inr (hsn ▸ Nat.le_refl _)

theorem live_old (h : Good k) (hl : k.isLive n) : n < k.next := by
  obtain ⟨s, hs, hn, _⟩ := isLive_iff.mp hl
  exact hn ▸ h.scopesOld s hs

/-- Those that are open after some closed were open before. -/
theorem shut_scopes (k : Control) (which : Scope → Bool) : ∀ s ∈ (k.shut which).control.scopes, s.live = true → s ∈ k.scopes := by
  intro s hs hl
  obtain ⟨x, hx, he⟩ := List.mem_map.mp (show s ∈ (k.closing which).scopes from hs)
  split at he
  · rw [← he] at hl; cases hl
  · exact he ▸ hx

theorem open_good (h : Good k) (chain : List Nat) (kind key : Nat) :
    Good (k.openScope chain kind key).control ∧ After k (k.openScope chain kind key).control := by
  unfold Control.openScope
  split
  · exact ⟨h, .rfl⟩
  · next hc =>
    split
    · exact ⟨h, .rfl⟩
    · next hnew =>
      have hs := shut_good h (·.isIn chain kind)
      have hg := grow_good (stay := .always) hs.1 (chain := chain) (kind := kind) (key := key) (fun n hn => by
        simp only [Bool.or_eq_true, not_or, Bool.not_eq_true', Bool.not_eq_false] at hc
        show n < k.next
        exact live_old h (List.all_eq_true.mp hc.1 n hn)) (fun s hm hl he => hnew (by
        refine List.any_eq_true.mpr ⟨s, shut_scopes k _ s hm hl, ?_⟩
        simp [Scope.isIn, hl, he.1, he.2.1, he.2.2]))
      exact ⟨hg.1, hs.2.trans hg.2⟩

/-- Who keeps a scope matters to nobody but `forget`. -/
theorem mark_good (h : Good k) (scope : Nat) (stay : Stay) : Good (k.mark scope stay) ∧ After k (k.mark scope stay) := by
  let f (s : Scope) : Scope := if s.num = scope then { s with stay } else s
  have same (s : Scope) : (f s).num = s.num ∧ (f s).kind = s.kind ∧ (f s).key = s.key ∧ (f s).chain = s.chain ∧ (f s).live = s.live := by
    unfold f; split <;> exact ⟨rfl, rfl, rfl, rfl, rfl⟩
  have live (n : Nat) : (k.mark scope stay).isLive n = k.isLive n := by
    show (k.scopes.map f).any _ = _
    rw [List.any_map]
    congr 1
    funext s
    simp only [Function.comp, (same s).1, (same s).2.2.2.2]
  constructor
  · refine ⟨h.tasks, fun t ht n hn => by rw [live]; exact h.live t ht n hn, h.codeNums, h.codeOld, h.agree, ?_, ?_, ?_, ?_, ?_⟩
    · intro s hs
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp (show s ∈ k.scopes.map f from hs)
      rw [(same x).1]; exact h.scopesOld x hx
    · intro s hs
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp (show s ∈ k.scopes.map f from hs)
      rw [(same x).1, (same x).2.2.2.1]; exact h.scopesChain x hx
    · exact List.pairwise_map.mpr (h.scopesNums.imp fun {a b} hab => by rwa [(same a).1, (same b).1])
    · intro s hs
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp (show s ∈ k.scopes.map f from hs)
      rw [(same x).1, (same x).2.2.2.1]; exact h.scopesDown x hx
    · refine List.pairwise_map.mpr (h.scopesOne.imp fun {a b} hab => ?_)
      obtain ⟨_, a2, a3, a4, a5⟩ := same a
      obtain ⟨_, b2, b3, b4, b5⟩ := same b
      unfold Differ
      rw [a2, a3, a4, a5, b2, b3, b4, b5]
      exact hab
  · exact { After.rfl (k := k) with live := fun n hn => .inl (live n ▸ hn) }

theorem entry_good (h : Good k) (scope kind key : Nat) (shown : Bool) :
    Good (k.entry scope kind key shown).control ∧ After k (k.entry scope kind key shown).control := by
  unfold Control.entry
  split
  · exact ⟨h, .rfl⟩
  · next home hf =>
    have hm := List.mem_of_find?_eq_some hf
    split
    · split
      · exact mark_good h _ _
      · exact ⟨h, .rfl⟩
    · next hnew =>
      refine grow_good h (fun n hn => ?_) fun s hs hl he => ?_
      · have hc := h.scopesChain home hm
        cases hh : home.chain with
        | nil => rw [hh] at hn; cases hn
        | cons a rest =>
          have hd := h.scopesDown home hm
          rw [hh] at hc hn hd
          simp only [List.head?_cons, Option.some.injEq] at hc
          have ho := h.scopesOld home hm
          rcases List.mem_cons.mp hn with rfl | hn
          · exact hc ▸ ho
          · exact Nat.lt_trans (hd n hn) ho
      · have := List.find?_eq_none.mp hnew s hs
        simp [Scope.isIn, hl, he.1, he.2.1, he.2.2] at this

theorem leave_good (h : Good k) (scope name : Nat) :
    Good (k.leave scope name).control ∧ After k (k.leave scope name).control := by
  have hs := stop_good h fun t => t.fetches scope name && !k.waited t
  unfold Control.leave Control.cancel
  simp only
  split
  · have hm := mark_good hs.1 scope (.left k.next)
    have hn := next_good (n := k.next + 1) hm.1 (Nat.le_succ _)
    exact ⟨hn.1, hs.2.trans (hm.2.trans hn.2)⟩
  · exact hs

theorem leave_code (k : Control) (scope name : Nat) : (k.leave scope name).control.code = k.code := by
  unfold Control.leave; simp only; split <;> rfl

/-- Opening doesn't look at the running task. -/
theorem open_with (k : Control) (t : Task) (chain : List Nat) (kind key : Nat) :
    ((k.with t).openScope chain kind key).control = { (k.openScope chain kind key).control with running := some t } := by
  have live : (k.with t).isLive = k.isLive := rfl
  unfold Control.openScope
  rw [live]
  by_cases h1 : (!chain.all k.isLive || chain.isEmpty) = true
  · rw [ite_eq_left h1, ite_eq_left h1]
  · rw [ite_eq_right h1, ite_eq_right h1]
    by_cases h2 : (k.scopes.any fun s => s.live && s.isIn chain kind && s.key = key) = true
    · rw [ite_eq_left h2, ite_eq_left h2]
    · rw [ite_eq_right h2, ite_eq_right h2]
      rfl

theorem open_with_ops (k : Control) (t : Task) (chain : List Nat) (kind key : Nat) :
    ((k.with t).openScope chain kind key).ops = (k.openScope chain kind key).ops := by
  have live : (k.with t).isLive = k.isLive := rfl
  unfold Control.openScope
  rw [live]
  by_cases h1 : (!chain.all k.isLive || chain.isEmpty) = true
  · rw [ite_eq_left h1, ite_eq_left h1]
  · rw [ite_eq_right h1, ite_eq_right h1]
    by_cases h2 : (k.scopes.any fun s => s.live && s.isIn chain kind && s.key = key) = true
    · rw [ite_eq_left h2, ite_eq_left h2]
    · rw [ite_eq_right h2, ite_eq_right h2]
      rfl

/-! ## A step of a task -/

theorem resume_good (h : Good (k.with t)) (a : Answer) :
    Good (resume k t a).control ∧ After (k.with t) (resume k t a).control := by
  cases a with
  | ok v => exact same_good h ⟨.rfl, fun _ h => h⟩
  | failed =>
    simp only [resume]
    split
    · exact over_good h _ _ _
    · exact same_good h ⟨.rfl, fun _ h => h⟩
  | undone => exact over_good h _ _ _
  | bug => exact over_good h _ _ _

theorem wait_good (h : Good (k.with t)) (hs : Same t t') (hw : ∀ c, t'.wait ≠ .call c) (outs : List Out) :
    Good (pause k t' outs).control ∧ After (k.with t) (pause k t' outs).control := by
  have h' := same_good h ⟨hs, fun c hc => absurd hc (hw c)⟩
  have hp := pause_good h'.1 hw outs
  exact ⟨hp.1, h'.2.trans hp.2⟩

/-- The parts of a task, which all have numbers of their own -/
theorem split_good (h : Good (k.with t)) (parts : List (Nat × Val)) (place : Nat) (by_ : Task) (hs : ∀ n ∈ by_.scopes, k.isLive n)
    (hv : ∃ m, (by_.ver, m) ∈ k.code ∧ ∀ x ∈ parts, m.funs.any (·.1 = x.1) = true) :
    let k' : Control := { k with next := k.next + parts.length, tasks := k.tasks ++ by_.split k.next place parts }
    Good (k'.with t) ∧ After (k.with t) (k'.with t) := by
  induction parts generalizing k place with
  | nil => simp only [Task.split, List.append_nil]; exact ⟨h, .rfl⟩
  | cons x rest ih =>
    obtain ⟨m, hm, hf⟩ := hv
    have ha := add_good
      (new := { id := k.next, job := .part place, scopes := by_.scopes, ver := by_.ver, fn := x.1, regs := newRegs x.2
                wait := .got (.ok x.2), outers := by_.id :: by_.outers })
      h rfl (by simp) ⟨m, hm, hf x (by simp)⟩ hs (by simp [Job.key])
    have hr := ih ha.1 (place + 1) hs ⟨m, hm, fun y hy => hf y (by simp [hy])⟩
    simp only [List.append_assoc, List.cons_append, List.nil_append] at hr
    simp only [Task.split, List.length_cons, Nat.add_comm rest.length 1, ← Nat.add_assoc]
    exact ⟨hr.1, ha.2.trans hr.2⟩

theorem yes {b : Bool} (h : ¬(!b) = true) : b = true := by cases b <;> simp at h ⊢

/-- The new run of a `single fn` that nobody runs -/
theorem single_adds (h : Good (k.with t)) {v : Val} {job : Job} (hf : (t :: k.tasks).find? (·.runs job (t.scopes.drop up)) = none)
    (hc : ¬((t.scopes.drop up).isEmpty || !(t.scopes.drop up).all k.isLive ||
      !(k.code.any fun c => c.1 = t.ver && c.2.funs.any (·.1 = name))) = true) :
    let new : Task := { id := k.next, job, scopes := t.scopes.drop up, ver := t.ver, fn := name
                        regs := newRegs v, wait := .got (.ok v) }
    let k' : Control := { k with next := k.next + 1, tasks := k.tasks ++ [new] }
    Good (k'.with t) ∧ After (k.with t) (k'.with t) := by
  rw [Bool.or_eq_true, Bool.or_eq_true, not_or, not_or] at hc
  have hl := List.all_eq_true.mp (yes hc.1.2)
  obtain ⟨⟨v, m⟩, hc, hv⟩ := List.any_eq_true.mp (yes hc.2)
  rw [Bool.and_eq_true, decide_eq_true_eq] at hv
  refine add_good h rfl (by simp) ⟨m, by rw [← hv.1]; exact hc, hv.2⟩ hl ?_
  intro x hx _ hk hs
  have := List.find?_eq_none.mp hf x hx
  simp only [Task.runs, Bool.and_eq_true, decide_eq_true_eq, not_and] at this
  exact this hk.symm hs.symm

/-- The parts of the running task -/
theorem together_adds (h : Good (k.with t)) {parts : List (Nat × Nat)} (f : Nat → Val)
    (hc : ¬(parts.isEmpty || !(k.code.any fun c => c.1 = t.ver && parts.all fun x => c.2.funs.any (·.1 = x.1))) = true)
    (hw : k.canWait t = true) :
    let k' : Control := { k with
      next := k.next + parts.length, tasks := k.tasks ++ t.split k.next 0 (parts.map fun x => (x.1, f x.2)) }
    Good (k'.with t) ∧ After (k.with t) (k'.with t) := by
  rw [Bool.or_eq_true, not_or] at hc
  obtain ⟨⟨v, m⟩, hm, hv⟩ := List.any_eq_true.mp (yes hc.2)
  rw [Bool.and_eq_true, decide_eq_true_eq] at hv
  have hs := split_good h (parts.map fun x => (x.1, f x.2)) 0 t (canWait_live hw)
    ⟨m, hv.1 ▸ hm, by
      intro x hx
      obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
      exact List.all_eq_true.mp hv.2 y hy⟩
  simpa only [List.length_map] using hs

theorem exec_good (h : Good (k.with t)) (m : Mem) (i : Ins) :
    Good (exec k m t i).control ∧ After (k.with t) (exec k m t i).control := by
  have go {t' : Task} (hs : Same t t') (hw : t'.wait = t.wait) : Good (k.with t') ∧ After (k.with t) (k.with t') :=
    same_good h ⟨hs, fun c hc => hw ▸ hc⟩
  have over (a : Answer) (ops : List Op) (out : Out) := over_good h a ops out
  cases i with
  | num r n => exact go .rfl rfl
  | add r a n => simp only [exec]; split <;> first | exact go .rfl rfl | exact over _ _ _
  | read r up name => simp only [exec]; split <;> first | exact go .rfl rfl | exact over _ _ _
  | peek r up kind key name => simp only [exec]; split <;> exact go .rfl rfl
  | write up name a => simp only [exec]; split <;> first | exact go .rfl rfl | exact over _ _ _
  | more => simp only [exec]; (repeat' split) <;> first | exact go .rfl rfl | exact over _ _ _
  | make r => exact go .rfl rfl
  | get r a name => simp only [exec]; split <;> first | exact go .rfl rfl | exact over _ _ _
  | set a name r => simp only [exec]; split <;> first | exact go .rfl rfl | exact over _ _ _
  | call r effect a undo => exact call_good h _ ⟨.rfl, fun _ h => h⟩ rfl
  | single r name up a undo =>
    simp only [exec]
    split
    · split
      · refine wait_good h ?_ ?_ _ <;> first | exact .rfl | simp
      · refine wait_good h ?_ ?_ _ <;> first | exact .rfl | simp
    · next hf =>
      split
      · exact over _ _ _
      · next hc =>
        have ha := single_adds (v := (k.called name (t.scopes.drop up) (t.regs.getD a (.num 0))).2) h hf hc
        have hw := wait_good (t' := { t with place := t.place + 1, wait := .run k.next, into := r, undo := undo }) ha.1 .rfl
          (by simp) [.began k.next t.ver]
        exact ⟨hw.1, ha.2.trans hw.2⟩
  | together r parts undo =>
    simp only [exec]
    split
    · exact over _ _ _
    · next hc =>
      split
      · exact stopped_good h
      · next hw =>
        have hw : k.canWait t = true := by simpa using hw
        have hs := together_adds h (fun a => t.regs.getD a (.num 0)) hc hw
        have hw := wait_good (t' := { t with place := t.place + 1, wait := .parts, into := r, undo := undo }) hs.1 .rfl
          (by simp) ((t.split k.next 0 (parts.map fun x => (x.1, t.regs.getD x.2 (.num 0)))).map fun x => .began x.id t.ver)
        exact ⟨hw.1, hs.2.trans hw.2⟩
  | enter up kind key =>
    simp only [exec]
    split
    · exact stopped_good h
    · split
      · have hn := next_good (n := k.next + 1) h (Nat.le_succ _)
        have ho := over_good (k := { k with next := k.next + 1 }) hn.1 .bug [.back t.id t.part] (.ended t.id .bug none)
        exact ⟨ho.1, hn.2.trans ho.2⟩
      · have h1 := open_good h (t.scopes.drop up) kind key
        rw [open_with] at h1
        have h2 := same_good (t' := { t with place := t.place + 1 }) h1.1 ⟨.rfl, fun _ h => h⟩
        exact ⟨h2.1, h1.2.trans h2.2⟩
  | exit up kind =>
    have h1 := shut_good h (·.isIn (t.scopes.drop up) kind)
    have h2 := same_good (t := t) (t' := { t with place := t.place + 1 })
      (k := (k.shut (·.isIn (t.scopes.drop up) kind)).control) h1.1 ⟨.rfl, fun _ h => h⟩
    exact ⟨h2.1, h1.2.trans h2.2⟩
  | forget up kind key =>
    simp only [exec]
    split
    · exact stopped_good h
    · have h1 := shut_good h fun s => s.isIn (t.scopes.drop up) kind && s.key = key
      have h2 := same_good (t := t) (t' := { t with place := t.place + 1 })
        (k := (k.shut fun s => s.isIn (t.scopes.drop up) kind && s.key = key).control) h1.1 ⟨.rfl, fun _ h => h⟩
      exact ⟨h2.1, h1.2.trans h2.2⟩
  | undo => exact go .rfl rfl
  | tell what a => exact go .rfl rfl
  | quit =>
    simp only [exec]
    split
    · exact over_good h _ _ _
    · exact stopped_good h
  | done a => exact over _ _ _
  | fail => exact over _ _ _
  | bug => exact over _ _ _

/-! ## Between events -/

/-- At most two versions, and an old one only as long as a task needs it. -/
structure Tidy (k : Control) : Prop where
  two : k.code.length ≤ 2
  used : k.running = none → ∀ c ∈ k.code.drop 1, k.tasks.any (·.ver = c.1) = true

theorem tidy_code (k : Control) : k.tidy.code.Sublist k.code := by
  unfold Control.tidy
  have := (List.Sublist.refl (k.code.take 1)).append (List.filter_sublist (l := k.code.drop 1)
    (p := fun c => k.tasks.any (·.ver = c.1)))
  rwa [List.take_append_drop] at this

theorem tidy_live (k : Control) (n : Nat) : k.tidy.isLive n = k.isLive n := by
  rw [Bool.eq_iff_iff, isLive_iff, isLive_iff]
  constructor
  · rintro ⟨s, hs, h⟩
    exact ⟨s, (List.mem_filter.mp hs).1, h⟩
  · rintro ⟨s, hs, h⟩
    exact ⟨s, List.mem_filter.mpr ⟨hs, h.2⟩, h⟩

theorem tidy_good (h : Good k) (hr : k.running = none) : Good k.tidy ∧ After k k.tidy := by
  have hall : k.tidy.all = k.all := rfl
  constructor
  · refine ⟨⟨?_, h.tasks.apart⟩, ?_, h.codeNums.sublist (tidy_code k), fun c hc => h.codeOld c ((tidy_code k).subset hc),
      h.agree.sublist (tidy_code k), fun s hs => h.scopesOld s (List.mem_filter.mp hs).1,
      fun s hs => h.scopesChain s (List.mem_filter.mp hs).1, h.scopesNums.sublist List.filter_sublist,
      fun s hs => h.scopesDown s (List.mem_filter.mp hs).1, h.scopesOne.sublist List.filter_sublist⟩
    · intro t ht
      rw [hall] at ht
      obtain ⟨h1, h2, m, hm, hf⟩ := h.tasks.known t ht
      refine ⟨h1, h2, m, ?_, hf⟩
      have hm' := hm
      rw [← List.take_append_drop 1 k.code] at hm'
      refine List.mem_append.mpr ((List.mem_append.mp hm').imp id fun hm => List.mem_filter.mpr ⟨hm, ?_⟩)
      have : t ∈ k.tasks := by simpa [Control.all, hr] using ht
      exact List.any_eq_true.mpr ⟨t, this, by simp⟩
    · intro t ht n hn
      rw [tidy_live]
      exact h.live t ht n hn
  · exact ⟨Nat.le_refl _, fun t ht => .inl ⟨t, ht, .rfl⟩, fun t ht _ hc => .inl ⟨t, ht, hc, .rfl⟩,
      fun c hc => .inl ((tidy_code k).subset hc), fun n hn => .inl (tidy_live k n ▸ hn)⟩

theorem tidy_used (k : Control) : ∀ c ∈ k.tidy.code.drop 1, k.tidy.tasks.any (·.ver = c.1) = true := by
  intro c hc
  unfold Control.tidy at hc
  cases hk : k.code with
  | nil => simp [hk] at hc
  | cons x rest =>
    simp only [hk, List.take_succ_cons, List.take_zero, List.drop_succ_cons, List.drop_zero, List.cons_append,
      List.nil_append] at hc
    exact (List.mem_filter.mp hc).2

/-- Any step whose plan is tidied, when it didn't add a version -/
theorem plan_tidy {p : Plan} (h : Good p.control) (ha : After k p.control) (hc : p.control.code.length ≤ 2) :
    (Good p.tidy.control ∧ After k p.tidy.control) ∧ Tidy p.tidy.control := by
  unfold Plan.tidy
  split
  · next hr => exact ⟨⟨h, ha⟩, hc, fun hn => by simp [hn] at hr⟩
  · next hr =>
    have hr : p.control.running = none := by simpa using hr
    have ht := tidy_good h hr
    exact ⟨⟨ht.1, ha.trans ht.2⟩, Nat.le_trans (tidy_code _).length_le hc, fun _ => tidy_used _⟩

theorem start_good (h : Good k) (hr : k.running = none) (scope fn : Nat) (job : Job) (input : Val)
    (hj : ∀ s ∈ k.scopes, s.num = scope → ∀ x ∈ k.tasks, job.key ≠ none → job.key = x.job.key → s.chain ≠ x.scopes) :
    Good (k.start scope fn job input).control ∧ After k (k.start scope fn job input).control := by
  unfold Control.start
  split
  · next s ver code rest hf hc =>
    split
    · next hfn =>
      have hs := List.mem_of_find?_eq_some hf
      have hsn := List.find?_some hf
      simp only [Bool.and_eq_true, decide_eq_true_eq] at hsn
      have hn := next_good (n := k.next + 1) h (Nat.le_succ _)
      have hall : k.all = k.tasks := by simp [Control.all, hr]
      have ht := hn.1.tasks
      rw [show Control.all { k with next := k.next + 1 } = k.all from rfl, hall] at ht
      constructor
      · refine { hn.1 with tasks := TasksGood.cons ht ?_ ?_ }
        · exact ⟨Nat.lt_succ_self _, by simp, code, by simp [hc], hfn⟩
        · intro x hx
          refine ⟨fun he => ?_, by simp, fun hn he => hj s hs hsn.1 x hx hn he⟩
          have := (h.tasks.known x (hall ▸ hx)).1
          rw [← he] at this
          exact Nat.lt_irrefl _ this
      · refine ⟨Nat.le_succ _, ?_, hn.2.calls, hn.2.code, hn.2.live⟩
        intro x hx
        rcases List.mem_cons.mp hx with rfl | hx
        · exact .inr (Nat.le_refl _)
        · exact .inl ⟨x, hall ▸ hx, .rfl⟩
    · exact ⟨h, .rfl⟩
  · exact ⟨h, .rfl⟩

/-- A waiting task goes on: it's taken out of those that wait. -/
theorem taken_good (h : Good k) (hr : k.running = none) (ht : t ∈ k.tasks) :
    Good (({ k with tasks := k.tasks.filter (·.id ≠ t.id) } : Control).with t) ∧
      After k (({ k with tasks := k.tasks.filter (·.id ≠ t.id) } : Control).with t) := by
  have hall : k.all = k.tasks := by simp [Control.all, hr]
  have hg := hall ▸ h.tasks
  constructor
  · refine { h with tasks := (hg.sub List.filter_sublist).cons (hg.known t ht) ?_, live := ?_ }
    · intro x hx
      have hx := List.mem_filter.mp hx
      refine apart_of_mem hg.apart ht hx.1 fun he => ?_
      simp [he] at hx
    · exact fun x hx => h.live x (List.mem_filter.mp hx).1
  · refine ⟨Nat.le_refl _, ?_, ?_, fun _ h => .inl h, fun _ h => .inl h⟩
    · intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact .inl ⟨x, hall ▸ ht, .rfl⟩
      · exact .inl ⟨x, hall ▸ (List.mem_filter.mp hx).1, .rfl⟩
    · exact fun x hx c hc => .inl ⟨x, (List.mem_filter.mp hx).1, hc, .rfl⟩

/-! ## A new version -/

theorem stop_code (k : Control) (which : Task → Bool) : (k.stop which).control.code = k.code := rfl

theorem load_good (h : Good k) (ht : Tidy k) (hr : k.running = none) (new : Module) (now : Bool) :
    (Good (k.load new now).tidy.control ∧ After k (k.load new now).tidy.control) ∧ Tidy (k.load new now).tidy.control := by
  unfold Control.load Control.inWay Control.full
  simp only
  split
  · exact plan_tidy h .rfl ht.two
  · generalize hfits : k.code.all (·.2.fits new) = fits
    generalize hfull : (decide (k.code.length ≥ 2) && k.code.all fun c => k.tasks.any fun t => t.ver = c.1 && !k.rests t) = full
    generalize hlast : (k.code.getLast?.map (·.1)).getD 0 = last
    let which : Task → Bool := fun t => !fits || (full && t.ver = last) || k.rests t
    have hs := stop_good h which
    have hsr : (k.stop which).control.running = none := hr
    have hnum : (k.stop which).control.next = k.next := rfl
    have hcode : (k.stop which).control.code = k.code := rfl
    have stays : ∀ t ∈ (k.stop which).control.tasks, ∃ x ∈ k.tasks, x.ver = t.ver ∧ which x = false := by
      obtain ⟨f, q, hf, hq, he⟩ := stop_tasks k which
      rw [he]
      intro t ht
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
      have hx := List.mem_filter.mp hx
      exact ⟨x, hx.1, (hf x).1.2.2.2.1, hq x hx.1 hx.2⟩
    have hn := next_good (n := k.next + 1) hs.1 (hnum ▸ Nat.le_succ _)
    let k2 (k1 : Control) (ops outs) : Plan :=
      ⟨{ k1 with next := k.next + 1, code := (k.next, new) :: k.code }, ops, outs⟩
    show (Good (k2 (k.stop which).control _ _).tidy.control ∧ After k (k2 (k.stop which).control _ _).tidy.control) ∧
      Tidy (k2 (k.stop which).control _ _).tidy.control
    simp only [k2]
    clear k2
    generalize (k.stop which).control = k1 at *
    unfold Plan.tidy
    simp only [hsr, Option.isSome_none, Bool.false_eq_true, ite_false]
    -- Everything that stays when it doesn't fit is nothing at all, so the code goes too.
    have hused : ∀ c ∈ k.code, k1.tasks.any (·.ver = c.1) = true → fits = true := by
      intro c _ hc
      obtain ⟨t, ht, _⟩ := List.any_eq_true.mp hc
      obtain ⟨x, _, _, this⟩ := stays t ht
      simp only [which, Bool.or_eq_false_iff, Bool.not_eq_false'] at this
      exact this.1.1
    generalize hk2 : ({ k1 with next := k.next + 1, code := (k.next, new) :: k.code, running := none } : Control) = k2
    have hcode2 : k2.tidy.code = (k.next, new) :: k.code.filter fun c => k1.tasks.any (·.ver = c.1) := by
      subst hk2; simp [Control.tidy]
    have hnums : ((k.next, new) :: k.code).Pairwise (·.1 ≠ ·.1) :=
      List.pairwise_cons.mpr ⟨fun c hc => Ne.symm (Nat.ne_of_lt (h.codeOld c hc)), h.codeNums⟩
    have hsub : k2.tidy.code.Sublist ((k.next, new) :: k.code) := by
      rw [hcode2]; exact List.filter_sublist.cons_cons _
    have hall : k2.tidy.all = k1.tasks := by subst hk2; simp [Control.all, Control.tidy]
    have hall1 : k1.all = k1.tasks := by simp [Control.all, hsr]
    refine ⟨⟨⟨⟨?_, ?_⟩, ?_, hnums.sublist hsub, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩, ?_⟩, ?_, ?_⟩
    · intro t ht
      rw [hall, ← hall1] at ht
      obtain ⟨h1, h2, m, hm, hf⟩ := hn.1.tasks.known t ht
      have hnext : k2.tidy.next = k.next + 1 := by subst hk2; rfl
      refine ⟨hnext ▸ h1, hnext ▸ h2, m, ?_, hf⟩
      rw [hcode2]
      refine List.mem_cons_of_mem _ (List.mem_filter.mpr ⟨hcode ▸ hm, ?_⟩)
      exact List.any_eq_true.mpr ⟨t, hall1 ▸ ht, by simp⟩
    · rw [hall, ← hall1]; exact hs.1.tasks.apart
    · intro t ht n hn'
      rw [tidy_live]
      subst hk2
      exact hs.1.live t ht n hn'
    · intro c hc
      have hnext : k2.tidy.next = k.next + 1 := by subst hk2; rfl
      rw [hnext]
      rcases List.mem_cons.mp (hsub.subset hc) with rfl | hc
      · exact Nat.lt_succ_self _
      · exact Nat.lt_succ_of_lt (h.codeOld c hc)
    · rw [hcode2]
      refine List.pairwise_cons.mpr ⟨fun c hc => ?_, h.agree.sublist List.filter_sublist⟩
      have hc := List.mem_filter.mp hc
      have := hused c hc.1 hc.2
      rw [← hfits] at this
      exact List.all_eq_true.mp this c hc.1
    · intro s hs'
      have hnext : k2.tidy.next = k.next + 1 := by subst hk2; rfl
      rw [hnext]
      have hs' := (List.mem_filter.mp hs').1
      subst hk2
      exact hn.1.scopesOld s hs'
    · intro s hs'
      have hs' := (List.mem_filter.mp hs').1
      subst hk2
      exact hs.1.scopesChain s hs'
    · subst hk2
      exact hs.1.scopesNums.sublist List.filter_sublist
    · intro s hs'
      have hs' := (List.mem_filter.mp hs').1
      subst hk2
      exact hs.1.scopesDown s hs'
    · subst hk2
      exact hs.1.scopesOne.sublist List.filter_sublist
    · have hnext : k2.tidy.next = k.next + 1 := by subst hk2; rfl
      refine ⟨hnext ▸ Nat.le_succ _, ?_, ?_, ?_, ?_⟩
      · intro t ht
        rw [hall, ← hall1] at ht
        exact hs.2.tasks t ht
      · intro t ht
        have ht : t ∈ k1.tasks := by subst hk2; exact ht
        exact hs.2.calls t ht
      · intro c hc
        rcases List.mem_cons.mp (hsub.subset hc) with rfl | hc
        · exact .inr (Nat.le_refl _)
        · exact .inl hc
      · intro n hl
        rw [tidy_live] at hl
        subst hk2
        exact hs.2.live n hl
    · -- At most one old version is left.
      rw [hcode2, List.length_cons]
      refine Nat.succ_le_succ ?_
      have h2 := ht.two
      cases hk : k.code with
      | nil => simp
      | cons a rest =>
        cases rest with
        | nil => exact List.length_filter_le _ _
        | cons b rest =>
          rw [hk] at h2
          have : rest = [] := by cases rest <;> simp at h2 ⊢
          subst this
          have two : k1.tasks.any (·.ver = a.1) = true → k1.tasks.any (·.ver = b.1) = true → False := by
            intro h1 h2
            have sub (v : Nat) (hv : k1.tasks.any (·.ver = v) = true) :
                (k.tasks.any fun t => t.ver = v && !k.rests t) = true := by
              obtain ⟨t, ht, hv⟩ := List.any_eq_true.mp hv
              obtain ⟨x, hx, hxv, hw⟩ := stays t ht
              simp only [which, Bool.or_eq_false_iff] at hw
              refine List.any_eq_true.mpr ⟨x, hx, ?_⟩
              rw [hxv, hw.2]; simpa using hv
            have full : full = true := by
              rw [← hfull, hk]
              simp only [List.length_cons, List.length_nil, List.all_cons, List.all_nil, sub _ h1, sub _ h2]
              rfl
            have last : last = b.1 := by rw [← hlast, hk]; rfl
            obtain ⟨t, ht, hv⟩ := List.any_eq_true.mp h2
            obtain ⟨x, _, hxv, this⟩ := stays t ht
            simp only [which, full, last, hxv, Bool.or_eq_false_iff, Bool.true_and] at this
            exact absurd hv (by simpa using this.1.2)
          rw [List.filter_cons, List.filter_cons]
          split
          · next h1 => split
                       · next h2 => exact (two h1 h2).elim
                       · simp
          · split <;> simp
    · intro _ c hc
      have := tidy_used k2 c
      exact this hc

/-! ## Every step -/

theorem over_code (k : Control) (t : Task) (a : Answer) (ops : List Op) (out : Out) :
    (k.over t a ops out).control.code = k.code := by unfold Control.over; split <;> rfl

theorem exec_code (k : Control) (m : Mem) (t : Task) (i : Ins) : (exec k m t i).control.code = k.code := by
  have pause (k : Control) (t : Task) (outs : List Out) : (pause k t outs).control.code = k.code := by
    unfold Live.pause; split <;> rfl
  have openScope (k : Control) (chain : List Nat) (kind key : Nat) : (k.openScope chain kind key).control.code = k.code := by
    unfold Control.openScope; split
    · rfl
    · split <;> rfl
  cases i <;> simp only [exec] <;> try first | rfl | exact over_code ..
  case more => (repeat' split) <;> first | rfl | exact over_code ..
  all_goals try (split <;> first | rfl | exact over_code ..)
  · exact pause _ _ _
  · split
    · split <;> exact pause _ _ _
    · split
      · exact over_code ..
      · exact pause _ _ _
  · split
    · exact over_code ..
    · split
      · rfl
      · exact pause _ _ _
  · split
    · rfl
    · split
      · exact over_code ..
      · exact openScope _ _ _ _

theorem resume_code (k : Control) (t : Task) (a : Answer) : (resume k t a).control.code = k.code := by
  cases a <;> simp only [resume] <;> try first | rfl | exact over_code ..
  split <;> first | rfl | exact over_code ..

theorem fetches_iff {t : Task} : t.fetches scope name = true ↔ t.job = .source name ∧ t.scopes.head? = some scope := by
  simp [Task.fetches]

/-- The same source can't be fetched by anybody else, once nobody fetches it. -/
theorem source_free (h : Good k) (hf : ∀ x ∈ k.tasks, x.fetches scope name = false) :
    ∀ s ∈ k.scopes, s.num = scope → ∀ x ∈ k.tasks, (Job.source name).key ≠ none →
      (Job.source name).key = x.job.key → s.chain ≠ x.scopes := by
  intro s hs hn x hx _ hk he
  have hc := h.scopesChain s hs
  rw [he, hn] at hc
  have : x.job = .source name := by cases hj : x.job <;> simp [hj, Job.key] at hk ⊢; exact hk.symm
  have := fetches_iff.mpr ⟨this, hc⟩
  rw [hf x hx] at this
  cases this

/-- No other run of an `after` that can start is there. -/
theorem after_free (h : Good k) (hf : k.canStart (scope, name) = true) :
    ∀ s ∈ k.scopes, s.num = scope → ∀ x ∈ k.tasks, (Job.on name).key ≠ none →
      (Job.on name).key = x.job.key → s.chain ≠ x.scopes := by
  intro s hs hn x hx _ hk he
  have hc := h.scopesChain s hs
  rw [he, hn] at hc
  have : x.job = .on name := by cases hj : x.job <;> simp [hj, Job.key] at hk ⊢; exact hk.symm
  have : (k.tasks.any fun t => t.job = .on name && t.scopes.head? = some scope) = true :=
    List.any_eq_true.mpr ⟨x, hx, by simp [this, hc]⟩
  simp [Control.canStart, this] at hf

theorem start_tidy (h : Tidy k) (scope fn : Nat) (job : Job) (input : Val) : Tidy (k.start scope fn job input).control := by
  unfold Control.start
  split
  · split
    · exact ⟨h.two, by simp⟩
    · exact h
  · exact h

theorem start_code (k : Control) (scope fn : Nat) (job : Job) (input : Val) :
    (k.start scope fn job input).control.code = k.code := by
  unfold Control.start
  split
  · split <;> rfl
  · rfl

theorem outside_good (h : Good k) (ht : Tidy k) (hr : k.running = none) (s : Step) :
    (Good (k.outside s).control ∧ After k (k.outside s).control) ∧ Tidy (k.outside s).control := by
  have same : (Good k ∧ After k k) ∧ Tidy k := ⟨⟨h, .rfl⟩, ht⟩
  -- A waiting task goes on.
  have goes {t : Task} (hm : t ∈ k.tasks) (a : Answer) : let p := resume { k with tasks := k.tasks.filter (·.id ≠ t.id) } t a
      (Good p.tidy.control ∧ After k p.tidy.control) ∧ Tidy p.tidy.control := by
    have h1 := taken_good h hr hm
    have h2 := resume_good h1.1 a
    exact plan_tidy h2.1 (h1.2.trans h2.2) (by rw [resume_code]; exact ht.two)
  cases s with
  | event scope fn input =>
    exact ⟨start_good h hr scope fn .event (.num input) (by simp [Job.key]), start_tidy ht ..⟩
  | wake id =>
    simp only [Control.outside]
    split
    · next hf =>
      split
      · exact goes (List.mem_of_find?_eq_some hf) _
      · exact same
    · exact same
  | answer call a =>
    simp only [Control.outside]
    split
    · next hf => exact goes (List.mem_of_find?_eq_some hf) _
    · exact same
  | refresh scope name =>
    simp only [Control.outside]
    split
    · split
      · exact same
      · have hs := stop_good h (·.fetches scope name)
        have h2 := start_good hs.1 hr scope name (.source name) (.num (k.keyOf scope)) (source_free hs.1 fun x hx => by
          obtain ⟨f, q, hf, hq, he⟩ := stop_tasks k (·.fetches scope name)
          rw [he] at hx
          obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
          have hy := hq y (List.mem_filter.mp hy).1 (List.mem_filter.mp hy).2
          cases hx : (f y).fetches scope name
          · rfl
          · have hx := fetches_iff.mp hx
            have hs := (hf y).1
            have : y.fetches scope name = true := by
              refine fetches_iff.mpr ⟨?_, hs.2.2.1 ▸ hx.2⟩
              have hk := hs.2.1
              rw [hx.1] at hk
              cases hj : y.job <;> simp [hj, Job.key] at hk ⊢
              exact hk
            rw [this] at hy; cases hy)
        exact plan_tidy h2.1 (hs.2.trans h2.2) (by
          show ((k.stop _).control.start _ _ _ _).control.code.length ≤ 2
          rw [start_code]
          exact ht.two)
    · next hf =>
      exact ⟨start_good h hr scope name (.source name) (.num (k.keyOf scope)) (source_free h fun x hx => by
        simpa using List.find?_eq_none.mp hf x hx), start_tidy ht ..⟩
  | leave scope name =>
    have hs := leave_good h scope name
    exact plan_tidy hs.1 hs.2 (by rw [leave_code]; exact ht.two)
  | entry scope kind key shown =>
    have hs := entry_good h scope kind key shown
    have he := entry_tasks k scope kind key shown
    exact ⟨hs, by show (k.entry ..).control.code.length ≤ 2; rw [he.2.2.1]; exact ht.two, fun hn => by
      show ∀ c ∈ (k.entry ..).control.code.drop 1, (k.entry ..).control.tasks.any _ = true
      rw [he.1, he.2.2.1]; exact ht.used (he.2.1 ▸ hn)⟩
  | on scope fn =>
    simp only [Control.outside]
    split
    · next hf => exact ⟨start_good h hr scope fn (.on fn) (.num 0) (after_free h hf), start_tidy ht ..⟩
    · exact same
  | forget kept held =>
    have hs := shut_good h (k.goes kept held)
    exact plan_tidy hs.1 hs.2 ht.two
  | load new now => exact load_good h ht hr new now
  | go => exact same
  | move i j => exact same
  | cut n => exact same
  | cancel => exact same
  | put => exact same
  | fetch => exact same

theorem own_good (h : Good k) (ht : Tidy k) (hr : k.running = none) (s : Step) (hs : k.own s = some p) :
    (Good p.control ∧ After k p.control) ∧ Tidy p.control := by
  have same : (Good k ∧ After k k) ∧ Tidy k := ⟨⟨h, .rfl⟩, ht⟩
  cases s with
  | cancel scope name =>
    cases hs
    have hs := stop_good h fun t => t.fetches scope name && !k.waited t
    exact plan_tidy hs.1 hs.2 ht.two
  | put => cases hs; exact same
  | fetch scope name loading =>
    cases hs
    split
    · exact same
    · next hf =>
      exact ⟨start_good h hr scope name (.source name) (.num (k.keyOf scope)) (source_free h fun x hx => by
        simp only [List.any_eq_true, not_exists, not_and, Bool.not_eq_true] at hf; exact hf x hx), start_tidy ht ..⟩
  | _ => cases hs

theorem act_good (h : Good k) (ht : Tidy k) (m : Mem) (s : Step) :
    (Good (act k m s).control ∧ After k (act k m s).control) ∧ Tidy (act k m s).control := by
  have same : (Good k ∧ After k k) ∧ Tidy k := ⟨⟨h, .rfl⟩, ht⟩
  unfold act
  split
  · next t hr =>
    split
    · split
      · next i _ =>
        have hk : ({ k with running := none } : Control).with t = k := by cases k; cases hr; rfl
        have he := exec_good (k := { k with running := none }) (t := t) (hk ▸ h) m i
        rw [hk] at he
        exact plan_tidy he.1 he.2 (by rw [exec_code]; exact ht.two)
      · exact same
    · exact same
  · next hr =>
    split
    · next ho => exact own_good h ht hr s ho
    split
    · next scope fn hn =>
      split
      · let k' : Control := { k with due := k.due.erase (scope, fn) }
        have h' : Good k' := h.known rfl rfl rfl rfl rfl
        have hs := start_good h' hr scope fn (.on fn) (.num 0) (after_free h' (List.find?_some hn))
        exact ⟨⟨hs.1, ⟨hs.2.next, hs.2.tasks, hs.2.calls, hs.2.code, hs.2.live⟩⟩, start_tidy (k := k') ⟨ht.two, ht.used⟩ ..⟩
      · exact same
    · exact outside_good h ht hr s

theorem plan_good (h : Good k) (ht : Tidy k) (m : Mem) (s : Step) :
    (Good (plan k m s).control ∧ After k (plan k m s).control) ∧ Tidy (plan k m s).control := by
  have ha := act_good h ht m s
  exact ⟨⟨ha.1.1.known rfl rfl rfl rfl rfl, ⟨ha.1.2.next, ha.1.2.tasks, ha.1.2.calls, ha.1.2.code, ha.1.2.live⟩⟩,
    ⟨ha.2.two, ha.2.used⟩⟩

/-! ## Cleanup -/

theorem move_job (p : Nat → Nat) (j : Job) : (j.move p).key = j.key := by cases j <;> rfl

theorem move_from (p : Nat → Nat) (t : Task) : From t (t.move p) := by
  refine ⟨⟨rfl, (move_job p t.job).symm, rfl, rfl, rfl⟩, fun c hc => ?_⟩
  simp only [Task.move] at hc
  cases hw : t.wait <;> simp [hw, Wait.move] at hc ⊢
  exact hc

theorem move_all (p : Nat → Nat) (k : Control) : (k.move p).all = k.all.map (·.move p) := by
  unfold Control.all Control.move
  cases k.running <;> simp

theorem move_good (h : Good k) (ht : Tidy k) (p : Nat → Nat) :
    (Good (k.move p) ∧ After k (k.move p)) ∧ Tidy (k.move p) := by
  refine ⟨⟨{ h with tasks := ?_, live := ?_ }, Nat.le_refl _, ?_, ?_, fun _ h => .inl h, fun _ h => .inl h⟩, ht.two, ?_⟩
  · rw [move_all]
    exact h.tasks.map _ (move_from p)
  · intro t ht
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
    exact h.live x hx
  · intro t ht
    rw [move_all] at ht
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
    exact .inl ⟨x, hx, (move_from p x).1⟩
  · intro t ht c hc
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp ht
    exact .inl ⟨x, hx, (move_from p x).2 c hc, (move_from p x).1⟩
  · intro hr c hc
    have hr : k.running = none := by cases h : k.running <;> simp [Control.move, h] at hr ⊢
    obtain ⟨t, ht, hv⟩ := List.any_eq_true.mp (ht.used hr c hc)
    exact List.any_eq_true.mpr ⟨_, List.mem_map_of_mem ht, hv⟩

/-! ## Every order of steps -/

theorem step_good {e : Engine} (h : Good e.control) (ht : Tidy e.control) (s : Step) :
    (Good (e.step s).1.control ∧ After e.control (e.step s).1.control) ∧ Tidy (e.step s).1.control := by
  have same : (Good e.control ∧ After e.control e.control) ∧ Tidy e.control := ⟨⟨h, .rfl⟩, ht⟩
  cases s with
  | move i j =>
    simp only [Engine.step]
    split
    · exact move_good h ht _
    · exact same
  | cut n =>
    simp only [Engine.step]
    split <;> exact same
  | _ => exact plan_good h ht e.mem _

theorem run_good {e : Engine} (h : Good e.control) (ht : Tidy e.control) (steps : List Step) :
    (Good (e.run steps).control ∧ After e.control (e.run steps).control) ∧ Tidy (e.run steps).control := by
  induction steps generalizing e with
  | nil => exact ⟨⟨h, .rfl⟩, ht⟩
  | cons s rest ih =>
    have hs := step_good h ht s
    have hr := ih hs.1.1 hs.2
    exact ⟨⟨hr.1.1, hs.1.2.trans hr.1.2⟩, hr.2⟩

theorem begin_good (m : Module) : Good (Engine.begin m).control ∧ Tidy (Engine.begin m).control := by
  refine ⟨⟨⟨?_, ?_⟩, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩, ?_, ?_⟩ <;> simp [Engine.begin, Control.all]

end Drip.Live
