import Drip.Proof

/-! A run that gives something its first value, a default or an order must not do what others notice. The check knows that of each
`Call`, but not of a `CallF`: which function runs is only known then. So the interpreter looks at it.

`quiet_good` says that this is enough: in a module that passes the check such a run never waits for an answer, never sets a state,
closes nothing and takes nothing back. It can only open one of many scopes, or tell something and go on. Both change nothing that
others hold. -/

namespace Drip

/-- No function that runs or waits may pause or set. -/
def Quiet (s : State) : Prop := s.quiet = true ∧ s.func.does = false ∧ ∀ w ∈ s.stack, w.func.does = false

/-- `P` holds for the result, or it ends without asking the engine for anything but to open a scope. -/
def Tame (P : α → Prop) : Run α → Prop
  | .ok a => P a
  | .error (.rest what _) => ∃ k inputs, what = .asks .Open k inputs
  | .error _ => True

theorem Tame.bind {P : α → Prop} {x : Run α} {f : α → Run β} (h : Tame P x) (hf : ∀ a, P a → Tame Q (f a)) : Tame Q (x >>= f) := by
  cases x with
  | ok a => exact hf a h
  | error e => cases e <;> first | exact h | trivial

theorem Tame.mono {x : Run α} (h : Tame P x) (hp : ∀ a, P a → Q a) : Tame Q x := by
  cases x with
  | ok a => exact hp a h
  | error e => cases e <;> first | exact h | trivial

/-- Only registers, the place in the code, steps, records and notes differ. -/
def Beside (o s : State) : Prop := s.func = o.func ∧ s.stack = o.stack ∧ s.quiet = o.quiet ∧ s.world.states = o.world.states

/-- For what reads something -/
abbrev Reads (x : Run α) : Prop := Tame (fun _ => True) x

section
variable {o s : State}

theorem reads_ok {a : α} : Reads (.ok a : Run α) := trivial
theorem reads_need {x : Option α} : Reads (need x) := by cases x <;> trivial
theorem reads_whole : Reads (whole n) := by unfold whole; dsimp only; split <;> trivial
theorem reads_floor : Reads (floor x) := by unfold floor; dsimp only; split <;> trivial
theorem reads_get : Reads (s.get r) := by
  unfold State.get
  split
  · split <;> trivial
  · trivial
theorem reads_int : Reads (s.int r) := by unfold State.int; split <;> trivial
theorem reads_num : Reads (s.num r) := by unfold State.num; split <;> trivial
theorem reads_bool : Reads (s.bool r) := by unfold State.bool; split <;> trivial
theorem reads_text : Reads (s.text r) := by unfold State.text; split <;> trivial
theorem reads_record : Reads (s.record r) := by unfold State.record; split <;> trivial
theorem reads_list : Reads (s.list r) := by unfold State.list; split <;> trivial
theorem reads_map : Reads (s.map r) := by unfold State.map; split <;> trivial
theorem reads_scope : Reads (s.scope r) := by unfold State.scope; split <;> trivial
theorem reads_key : Reads (s.key r) := by unfold State.key; split <;> trivial
theorem reads_pair : Reads (s.pair b c) := by unfold State.pair; split <;> trivial
theorem reads_span : Reads (s.span b n) := by unfold State.span; dsimp only; split <;> trivial
theorem reads_use : Reads (s.use n) := by unfold State.use; split <;> split <;> trivial
theorem reads_useIn : Reads (s.useIn kind r) := by
  unfold State.useIn
  split
  · exact reads_ok.bind fun _ _ => reads_use.bind fun _ _ => trivial
  · exact reads_scope.bind fun _ _ => reads_use.bind fun _ _ => trivial
theorem reads_field : Reads (Module.field m s types k v) := by
  unfold Module.field
  split
  · exact reads_need.bind fun _ _ => trivial
  · exact reads_need
  · trivial

theorem reads_told : Reads (Module.told m s i) :=
  reads_need.bind fun _ _ => reads_need.bind fun _ _ => reads_span.bind fun _ _ => reads_need

theorem reads_fold {f : β → α → Run β} (h : ∀ b a, Reads (f b a)) (xs : List α) (b : β) : Reads (xs.foldlM f b) := by
  induction xs generalizing b with
  | nil => trivial
  | cons a xs ih => exact (h b a).bind fun b _ => ih b

theorem reads_texts (xs : Array Value) : Reads (textsIn xs) := by
  unfold textsIn
  induction xs.toList with
  | nil => trivial
  | cons a xs ih =>
    rw [List.mapM_cons]
    refine Tame.bind (P := fun _ => True) ?_ fun _ _ => ih.bind fun _ _ => trivial
    split <;> trivial

theorem beside_refl : Beside s s := ⟨rfl, rfl, rfl, rfl⟩
theorem beside_steps (h : Beside o s) : Tame (Beside o) (s.useSteps n) := by unfold State.useSteps; split <;> first | exact h | trivial
theorem beside_put (h : Beside o s) : Tame (Beside o) (s.put r v) := by unfold State.put; split <;> first | exact h | trivial
theorem beside_row (h : Beside o s) : Tame (Beside o) (s.putRow a vs) := by unfold State.putRow; split <;> first | exact h | trivial
theorem beside_answer (h : Beside o s) : Tame (Beside o) (need (s.answer m vs)) := by
  cases e : s.answer m vs with
  | none => trivial
  | some s' =>
    simp only [State.answer, Option.bind_eq_bind, Option.bind_eq_some_iff] at e
    obtain ⟨i, _, row, _, e⟩ := e
    split at e <;> cases e
    exact h
end

set_option hygiene false in
/-- For an instruction that stays in its function -/
local macro "stays" : tactic => `(tactic| repeat' first
  | trivial
  | assumption
  | exact beside_put (by assumption)
  | exact beside_row (by assumption)
  | (refine Tame.bind (beside_steps (by assumption)) fun _ _ => ?_)
  | (refine Tame.bind (beside_put (by assumption)) fun _ _ => ?_)
  | (refine Tame.bind (P := fun _ => True) (by first
      | exact reads_need | exact reads_whole | exact reads_floor | exact reads_get | exact reads_int | exact reads_num | exact reads_bool
      | exact reads_text | exact reads_record | exact reads_list | exact reads_map | exact reads_scope | exact reads_key | exact reads_pair
      | exact reads_span | exact reads_use | exact reads_useIn | exact reads_field | exact reads_texts _
      | (refine reads_fold (fun _ _ => reads_field.bind fun _ _ => ?_) _ _; split <;> first | exact reads_whole | trivial)) fun _ _ => ?_)
  | split)

/-- The function that runs may call only one that does no more than itself. -/
theorem mayAll_quiet {f g : Func} (h : f.mayAll g = true) (hf : f.does = false) : g.does = false := by
  simp only [Func.mayAll, Func.does, Bool.and_eq_true, Bool.or_eq_true, Bool.or_eq_false_iff, Bool.not_eq_true'] at *
  rw [hf.1, hf.2] at h
  simpa using h

set_option maxHeartbeats 1000000 in
/-- One step of a quiet run -/
theorem quiet_step (g : Good m last s) (hq : Quiet s) :
    Tame (fun s' => Quiet s' ∧ s'.world.states = s.world.states) (m.step s) := by
  obtain ⟨st, hknown, g⟩ := g
  obtain ⟨i, hi, hc, _, _⟩ := func_ins g.func hknown
  obtain ⟨hquiet, hf, hstack⟩ := hq
  obtain ⟨hpauses, hsets⟩ := Bool.or_eq_false_iff.mp hf
  have near : ∀ {x : Run State}, Tame (Beside s) x → Tame (fun s' => Quiet s' ∧ s'.world.states = s.world.states) x := fun h =>
    h.mono fun a ⟨e1, e2, e3, e4⟩ => ⟨⟨e3.trans hquiet, by rw [e1]; exact hf, by rw [e2]; exact hstack⟩, e4⟩
  have here : Beside s s := beside_refl
  have enter : ∀ {s' : State} {g : Func} {a vs}, Beside s s' → g.does = false →
      Quiet (s'.enter a g vs) ∧ (s'.enter a g vs).world.states = s.world.states := fun ⟨e1, e2, e3, e4⟩ hg =>
    ⟨⟨e3.trans hquiet, hg, fun w hw => by
      rcases List.mem_cons.mp hw with rfl | hw
      · show Func.does _ = false; rw [e1]; exact hf
      · exact hstack w (e2 ▸ hw)⟩, e4⟩
  unfold Module.step
  simp only [hi]
  unfold Module.checkIns at hc
  cases hop : i.op <;> simp only [hop] at hc ⊢
  case Call =>
    refine (beside_steps here).bind fun s' hs' => ?_
    split
    · trivial
    · cases hg : m.funcs[i.at]? with
      | none => trivial
      | some g =>
        simp only [hg, Bool.and_eq_true] at hc
        exact reads_span.bind fun _ _ => enter hs' (mayAll_quiet hc.2.2 hf)
  case CallF =>
    refine reads_need.bind fun of _ => ?_
    split
    · trivial
    · refine reads_need.bind fun g _ => ?_
      split
      · trivial
      · next hg =>
        rw [hquiet, Bool.true_and, Bool.not_eq_true] at hg
        refine (beside_steps here).bind fun s' hs' => ?_
        split
        · trivial
        · exact reads_span.bind fun _ _ => enter hs' hg
    · trivial
  case Ret =>
    refine reads_span.bind fun vs _ => ?_
    unfold State.leave
    split
    · trivial
    · next f rest e =>
      exact ⟨⟨hquiet, hstack f (e ▸ .head _), fun w hw => hstack w (e ▸ .tail _ hw)⟩, rfl⟩
  case Tell => exact near ((beside_steps here).bind fun _ h => reads_told.bind fun _ _ => beside_answer h)
  case Open =>
    refine near ((beside_steps here).bind fun s' hs' => reads_need.bind fun row _ => reads_need.bind fun _ _ => reads_span.bind fun vs _ => ?_)
    split
    · exact ⟨_, _, rfl⟩
    · split
      · exact reads_use.bind fun _ _ => ⟨_, _, rfl⟩
      · trivial
  case SetS | AddF | AddS | Close | Undo | Quit | Ask | Single | Together | Forget => simp [hpauses, hsets] at hc
  all_goals exact near (by stays)

/-- **A quiet run of a module that passes the check never pauses but to open a scope, and changes no state.** -/
theorem quiet_good (hm : m.check = true) (g : Good m last s) (hq : Quiet s) (n : Nat) :
    Tame (fun s' => Quiet s' ∧ s'.world.states = s.world.states) (m.after s n) := by
  induction n generalizing s last with
  | zero => exact ⟨hq, rfl⟩
  | succ n ih =>
    have good := step_good hm g
    have quiet := quiet_step g hq
    unfold Module.after
    cases e : m.step s with
    | ok s' =>
      rw [e] at good quiet
      exact (ih good quiet.1).mono fun _ h => ⟨h.1, h.2.trans quiet.2⟩
    | error e' => rw [e] at quiet; cases e' <;> first | exact quiet | trivial

end Drip
