import Drip.Live.Proof

/-! Sources with inputs: an answer for one never reaches another, and forgetting takes only what nobody needs. -/

namespace Drip.Live

variable {k : Control}

/-- **Each set of inputs has one place.** Two open ones with the same inputs are the same. -/
theorem one_input (h : Reached e) (ha : a ∈ e.control.scopes) (hb : b ∈ e.control.scopes) (la : a.live = true) (lb : b.live = true)
    (kind : a.kind = b.kind) (place : a.chain.drop 1 = b.chain.drop 1) (key : a.key = b.key) : a = b := by
  have hp := h.good.1.scopesOne
  generalize e.control.scopes = l at *
  induction hp with
  | nil => cases ha
  | cons hx _ ih =>
    rcases List.mem_cons.mp ha with ea | ma <;> rcases List.mem_cons.mp hb with eb | mb
    · exact ea.trans eb.symm
    · exact absurd ⟨kind, place, key⟩ (ea ▸ hx _ mb (ea ▸ la) lb)
    · exact absurd ⟨kind.symm, place.symm, key.symm⟩ (eb ▸ hx _ ma (eb ▸ lb) la)
    · exact ih ma mb

/-- **What a task for one set of inputs does never reaches another**, `a` here: neither its answer nor anything else that it writes.
What `a` holds stays, or no loaded version knows it any more. -/
theorem input_stays_apart (h : Reached e) (ha : a ∈ e.control.scopes) (hb : b ∈ e.control.scopes) (other : a.num ≠ b.num)
    (place : a.chain.drop 1 = b.chain.drop 1) (s : Step) (load : ∀ new now, s ≠ .load new now) (sets : s.sets = false) (moves : ∀ i j, s ≠ .move i j)
    (own : ∀ t, e.control.acts s = some t → t.scopes = b.chain) :
    look (.slot a.num name) (e.step s).1.mem.cells = look (.slot a.num name) e.mem.cells ∨
      (e.step s).1.control.declared a.num name = false ∧ look (.slot a.num name) (e.step s).1.mem.cells = .num 0 := by
  refine changes_own h s load sets moves (h.good.1.scopesOld a ha) fun t ht hin => ?_
  rw [own t ht] at hin
  have hc := h.good.1.scopesChain b hb
  have hd := h.good.1.scopesDown a ha
  cases hh : b.chain with
  | nil => rw [hh] at hin; cases hin
  | cons n rest =>
    rw [hh] at hc hin place
    simp only [List.head?_cons, Option.some.injEq] at hc
    rcases List.mem_cons.mp hin with he | hin
    · exact other (he.trans hc)
    · exact Nat.lt_irrefl _ (hd a.num (place ▸ hin))

/-! ## Forgetting -/

theorem forget_live (k : Control) (kept : Nat) (held : List Nat) (n : Nat) : (k.closing (k.goes kept held)).isLive n = true ↔
    ∃ s ∈ k.scopes, s.num = n ∧ s.live = true ∧ ∀ g ∈ k.scopes, k.goes kept held g = true → g.num ∉ s.chain := by
  rw [isLive_iff]
  have gone (s : Scope) : (s.chain.any (· ∈ (k.scopes.filter fun s => s.live && k.goes kept held s).map (·.num))) = true ↔
      ∃ g ∈ k.scopes, k.goes kept held g = true ∧ g.num ∈ s.chain := by
    simp only [List.any_eq_true, decide_eq_true_eq, List.mem_map, List.mem_filter, Bool.and_eq_true]
    constructor
    · rintro ⟨_, hx, g, ⟨hg, _, hp⟩, rfl⟩
      exact ⟨g, hg, hp, hx⟩
    · rintro ⟨g, hg, hp, hx⟩
      have hl : g.live = true := by
        simp only [Control.goes, Control.isSpare, Control.isIdle, Bool.and_eq_true] at hp
        exact hp.1.1.1.1
      exact ⟨_, hx, g, ⟨hg, hl, hp⟩, rfl⟩
  constructor
  · rintro ⟨s, hs, hn, hl⟩
    obtain ⟨x, hx, he⟩ := List.mem_map.mp hs
    by_cases hg : (x.chain.any (· ∈ (k.scopes.filter fun s => s.live && k.goes kept held s).map (·.num))) = true
    · rw [ite_eq_left hg] at he
      rw [← he] at hl; cases hl
    · rw [ite_eq_right hg] at he
      subst he
      exact ⟨x, hx, hn, hl, fun g hm hp hin => hg ((gone x).mpr ⟨g, hm, hp, hin⟩)⟩
  · rintro ⟨s, hs, hn, hl, hno⟩
    refine ⟨s, List.mem_map.mpr ⟨s, hs, ite_eq_right fun hg => ?_⟩, hn, hl⟩
    obtain ⟨g, hm, hp, hin⟩ := (gone s).mp hg
    exact hno g hm hp hin

theorem free_none (a : Answer) (t : Task) : t.free [] a = t := by
  unfold Task.free
  split <;> simp

/-- While an `after` has to run, nothing is forgotten yet. -/
theorem forget_step {e : Engine} (idle : e.control.running = none) (kept : Nat) (held : List Nat) :
    (∃ d c q, (e.step (.forget kept held)).1.control = { e.control with due := d, changed := c, quiet := q }) ∨
    ∃ d c q, (e.step (.forget kept held)).1.control = { (e.control.forget kept held).tidy.control with due := d, changed := c, quiet := q } := by
  show (∃ d c q, ((act e.control e.mem (.forget kept held)).notice e.control e.mem (.forget kept held)).control = _) ∨
    ∃ d c q, ((act e.control e.mem (.forget kept held)).notice e.control e.mem (.forget kept held)).control = _
  cases hn : e.control.nextAfter with
  | some a => rw [act_waits idle hn e.mem (by simp) rfl]; exact .inl ⟨_, _, _, rfl⟩
  | none =>
    have : act e.control e.mem (.forget kept held) = (e.control.forget kept held).tidy := by simp only [act, idle, hn, Control.own, Control.outside]
    rw [this]; exact .inr ⟨_, _, _, rfl⟩

/-- **Forgetting stops no task**, so nothing that somebody waits for gets lost. -/
theorem forget_stops_nobody (h : Reached e) (idle : e.control.running = none) (kept : Nat) (held : List Nat) :
    (e.step (.forget kept held)).1.control.tasks = e.control.tasks := by
  have hg := h.good.1
  rcases forget_step idle kept held with ⟨_, _, _, hs⟩ | ⟨_, _, _, hs⟩ <;> rw [hs]
  show (e.control.forget kept held).tidy.control.tasks = _
  generalize e.control = k at *
  have ht : (k.forget kept held).tidy.control.tasks = (k.forget kept held).control.tasks := by
    unfold Plan.tidy; split <;> rfl
  rw [ht]
  let c := k.closing (k.goes kept held)
  show (c.stop fun t => !t.scopes.all c.isLive).control.tasks = c.tasks
  have none (x : Task) (hx : x ∈ c.tasks) : (!x.scopes.all c.isLive) = false := by
    rw [Bool.not_eq_eq_eq_not, Bool.not_false, List.all_eq_true]
    intro n hn
    obtain ⟨s, hs, hsn, hl⟩ := isLive_iff.mp (hg.live x hx n hn)
    refine (forget_live k kept held n).mpr ⟨s, hs, hsn, hl, fun g _ hp hin => ?_⟩
    simp only [Control.goes, Control.isSpare, Control.isIdle, Bool.and_eq_true, Bool.not_eq_true'] at hp
    have : k.isBusy g = true :=
      List.any_eq_true.mpr ⟨x, hx, List.any_eq_true.mpr ⟨n, hn, List.any_eq_true.mpr ⟨s, hs, by simp [hsn, hin]⟩⟩⟩
    rw [hp.1.1.2] at this
    cases this
  have whole (t : Task) : c.whole (fun t => !t.scopes.all c.isLive) t = false := by
    rw [Bool.eq_false_iff]
    intro hw
    obtain ⟨x, hx, hp⟩ := List.any_eq_true.mp hw
    simp only [Bool.and_eq_true] at hp
    rw [none x hx] at hp
    cases hp.1
  have gone : c.tasks.filter (c.whole fun t => !t.scopes.all c.isLive) = [] :=
    List.filter_eq_nil_iff.mpr fun t _ => by simp [whole]
  have stay : c.tasks.filter (!c.whole (fun t => !t.scopes.all c.isLive) ·) = c.tasks :=
    List.filter_eq_self.mpr fun t _ => by simp [whole]
  simp only [Control.stop, gone, stay, List.map_nil]
  exact (List.map_congr_left fun t _ => free_none .bug t).trans (List.map_id _)

/-- **What a screen shows is never forgotten**, and neither are the `kept` that were left last, nor those in `held`. `s` stays as it is when that is so
for it and for all that it's in. -/
theorem forget_keeps {e : Engine} {held : List Nat} (idle : e.control.running = none) (hs : s ∈ e.control.scopes) (hl : s.live = true)
    (needed : ∀ g ∈ e.control.scopes, g.num ∈ s.chain → g.stay = .always ∨ g.stay = .shown ∨ g.num ∈ held ∨
      (e.control.scopes.filter fun o => e.control.isSpare held o && g.since < o.since).length < kept) :
    (e.step (.forget kept held)).1.control.isLive s.num = true := by
  rcases forget_step idle kept held with ⟨_, _, _, he⟩ | ⟨_, _, _, he⟩ <;> rw [he]
  · exact isLive_iff.mpr ⟨s, hs, rfl, hl⟩
  show (e.control.forget kept held).tidy.control.isLive s.num = true
  have ht : (e.control.forget kept held).tidy.control.isLive s.num = (e.control.forget kept held).control.isLive s.num := by
    unfold Plan.tidy
    split
    · rfl
    · exact tidy_live _ _
  rw [ht]
  refine (forget_live e.control kept held s.num).mpr ⟨s, hs, rfl, hl, fun g hg hp hin => ?_⟩
  simp only [Control.goes, Bool.and_eq_true, decide_eq_true_eq] at hp
  rcases needed g hg hin with hn | hn | hn | hn
  · simp [Control.isSpare, Control.isIdle, hn] at hp
  · simp [Control.isSpare, Control.isIdle, hn] at hp
  · simp [Control.isSpare, hn] at hp
  · exact Nat.not_le_of_lt hn hp.2

end Drip.Live
