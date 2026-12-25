import Drip.Live.Whole

/-! Starts with `after`: when they have to run, and that they come before anything else. -/

namespace Drip.Live

/-- **While an `after` has to run and can, every other step changes nothing.** So no event and no answer comes between a change
and those that watch for it. `s` isn't cleanup here, which can come at any time and isn't seen, nor what the engine does by itself. -/
theorem after_is_first (h : Reached e) (idle : e.control.running = none) (hn : e.control.nextAfter = some a) (hs : s ≠ .go)
    (ho : e.control.own s = none)
    (moves : ∀ i j, s ≠ .move i j) (cuts : ∀ n, s ≠ .cut n) : e.step s = (e, [.refused]) := by
  have acts : e.control.acts s = none := by
    unfold Control.acts
    split
    · next x hx => cases idle.symm.trans hx
    · rw [hn]; rfl
  have sets : s.sets = false := by cases s <;> first | rfl | cases ho
  have hd := h.dues
  have due : e.control.due.filter e.control.afters.contains = e.control.due :=
    List.filter_eq_self.mpr fun a ha => by simpa using hd.1 a ha
  have planned : (⟨(plan e.control e.mem s).control, (plan e.control e.mem s).ops.foldl Mem.act e.mem⟩, (plan e.control e.mem s).outs)
      = (e, [Out.refused]) := by
    obtain ⟨k, m⟩ := e
    simp only at *
    have hc := hd.2 idle
    simp only [plan, act_waits idle hn m hs ho, Plan.notice, acts, sets, Bool.and_false, Bool.or_false, List.foldl_nil, Nat.sub_self, List.range_zero, List.map_nil,
      List.append_nil, ite_self, due, hc, Bool.false_and, Bool.false_eq_true, ite_false]
    cases k
    simp_all
  cases s with
  | move i j => exact absurd rfl (moves i j)
  | cut n => exact absurd rfl (cuts n)
  | _ => exact planned

/-- **When a task that no `after` began comes to a pause or an end, and something changed, all `after`s are due**: those of the
newest version in every open scope. `changed` holds from the first step that others can see. -/
theorem changes_are_seen {e : Engine} (ht : e.control.acts s = some t) (loud : t.id ∉ e.control.quiet)
    (moves : ∀ i j, s ≠ .move i j) (cuts : ∀ n, s ≠ .cut n) (rests : (e.step s).1.control.running = none)
    (changed : e.control.changed = true ∨ (plan e.control e.mem s).changes t e.mem = true ∨
      (plan e.control e.mem s).keeps t e.mem = true) :
    ∀ a, a ∈ (e.step s).1.control.due ↔ a ∈ (e.step s).1.control.afters := by
  have planned (rests : (plan e.control e.mem s).control.running = none) :
      ∀ a, a ∈ (plan e.control e.mem s).control.due ↔ a ∈ (plan e.control e.mem s).control.afters := by
    have hr : (act e.control e.mem s).control.running = none := rests
    intro a
    show a ∈ ((act e.control e.mem s).notice e.control e.mem s).control.due ↔ a ∈ (act e.control e.mem s).control.afters
    have hc : (e.control.changed || (act e.control e.mem s).changes t e.mem || (act e.control e.mem s).keeps t e.mem) = true := by
      rcases changed with h | h | h
      · simp [h]
      · have h : (act e.control e.mem s).changes t e.mem = true := h
        simp [h]
      · have h : (act e.control e.mem s).keeps t e.mem = true := h
        simp [h]
    have hq : e.control.quiet.contains t.id = false := by simpa using loud
    simp only [Plan.notice, ht, hr, hq, Option.isNone_none, Bool.not_false, Bool.true_and, Bool.and_true, hc, ite_true]
    simp only [List.mem_append, List.mem_filter, Bool.not_eq_true', List.contains_eq_mem, decide_eq_true_eq, decide_eq_false_iff_not]
    constructor
    · rintro (h | h)
      · exact h.2
      · exact h.1
    · intro h
      by_cases hd : a ∈ (act e.control e.mem s).control.due
      · exact .inl ⟨hd, h⟩
      · exact .inr ⟨h, fun h => hd h.1⟩
  cases s with
  | move i j => exact absurd rfl (moves i j)
  | cut n => exact absurd rfl (cuts n)
  | _ => exact planned rests

theorem over_due (k : Control) (t : Task) (a : Answer) (ops : List Op) (out : Out) : (k.over t a ops out).control.due = k.due := by
  unfold Control.over; split <;> rfl

theorem exec_due (k : Control) (m : Mem) (t : Task) (i : Ins) : (exec k m t i).control.due = k.due := by
  have pause (k : Control) (t : Task) (outs : List Out) : (pause k t outs).control.due = k.due := by
    unfold Live.pause; split <;> rfl
  have openScope (k : Control) (chain : List Nat) (kind key : Nat) : (k.openScope chain kind key).control.due = k.due := by
    unfold Control.openScope; split
    · rfl
    · split <;> rfl
  cases i <;> simp only [exec] <;> try first | rfl | exact over_due ..
  case more => (repeat' split) <;> first | rfl | exact over_due ..
  all_goals try (split <;> first | rfl | exact over_due ..)
  · exact pause _ _ _
  · split
    · split <;> exact pause _ _ _
    · split
      · exact over_due ..
      · exact pause _ _ _
  · split
    · exact over_due ..
    · split
      · rfl
      · exact pause _ _ _
  · split
    · rfl
    · split
      · exact over_due ..
      · exact openScope _ _ _ _

theorem tidy_due (p : Plan) : p.tidy.control.due = p.control.due := by unfold Plan.tidy; split <;> rfl

theorem start_running {k : Control} (hr : k.running = none) (h : (k.start scope fn job v).control.running = some t) :
    t.id = k.next ∧ t.job = job ∧ (k.start scope fn job v).control.next = k.next + 1 ∧ (k.start scope fn job v).control.quiet = k.quiet := by
  unfold Control.start at h ⊢
  split at h
  · split at h
    · cases h
      simp_all
    · cases hr.symm.trans h
  · cases hr.symm.trans h

/-- **What a task changes that an `after` began, or that such a task began, starts none again.** So they come to an end when each of
them does. -/
theorem quiet_starts_none {e : Engine} (hr : e.control.running = some t) (quiet : t.id ∈ e.control.quiet) :
    ∀ a ∈ (e.step .go).1.control.due, a ∈ e.control.due := by
  have due : (act e.control e.mem .go).control.due = e.control.due := by
    unfold act
    split
    · next x hx =>
      cases hr.symm.trans hx
      simp only [ite_true]
      split
      · exact (tidy_due _).trans (exec_due _ _ _ _)
      · rfl
    · next hx => cases hr.symm.trans hx
  intro a ha
  have ha : a ∈ ((act e.control e.mem .go).notice e.control e.mem .go).control.due := ha
  have hq : e.control.quiet.contains t.id = true := by simpa using quiet
  simp only [Plan.notice, Control.acts, hr, ite_true, hq, Bool.not_true, Bool.false_and, Bool.false_eq_true, ite_false, due,
    List.append_nil] at ha
  exact (List.mem_filter.mp ha).1

/-- A task that a quiet one starts is quiet too. -/
theorem quiet_passes_on {e : Engine} (hr : e.control.running = some t) (quiet : t.id ∈ e.control.quiet)
    (new : e.control.next ≤ n) (hn : n < (e.step .go).1.control.next) : n ∈ (e.step .go).1.control.quiet := by
  show n ∈ ((act e.control e.mem .go).notice e.control e.mem .go).control.quiet
  have hn : n < (act e.control e.mem .go).control.next := hn
  have hq : e.control.quiet.contains t.id = true := by simpa using quiet
  simp only [Plan.notice, Control.acts, hr, ite_true, hq]
  exact List.mem_append.mpr (.inr (List.mem_map.mpr ⟨n - e.control.next, List.mem_range.mpr (by omega), by omega⟩))

/-- The start that an `after` gets is quiet. -/
theorem after_is_quiet {e : Engine} (hr : e.control.running = none) (hn : e.control.nextAfter = some a)
    (ht : (e.step .go).1.control.running = some t) : t.id ∈ (e.step .go).1.control.quiet ∧ t.job = .on a.2 := by
  have hacts : e.control.acts .go = none := by simp [Control.acts, hr, hn]
  have ht : (act e.control e.mem .go).control.running = some t := ht
  show t.id ∈ ((act e.control e.mem .go).notice e.control e.mem .go).control.quiet ∧ _
  simp only [Plan.notice, hacts, hr, hn, Option.isNone_none, Option.isSome_some, Bool.and_self]
  rw [act_after hr hn] at ht ⊢
  have h := start_running (k := { e.control with due := e.control.due.erase a }) hr ht
  rw [h.2.2.2, h.2.2.1, h.1]
  exact ⟨List.mem_append.mpr (.inr (by simp)), h.2.1⟩

end Drip.Live
