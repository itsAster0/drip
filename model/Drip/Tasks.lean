import Drip.Proof

/-! Many tasks of many versions over one world. Any of them may go on at any time, answers can be anything of the right types,
and between two instructions of a task the others may do whatever leaves the world good.

`never_wrong_tasks` says that no task ever reads a value of another type, or a register that holds nothing. The engine here is
as wild as `docs/events.md` allows: it decides nothing by itself, so what the real one decides can't matter. -/

namespace Drip

inductive Status where
  | runs (s : State)
  /-- What it asked for isn't there yet. -/
  | waits (what : Rest) (s : State)
  | over (results : Array Value)
  /-- By a bug, by `Quit`, or because the engine stopped it -/
  | stopped

structure Task where
  mod : Module
  /-- The one that it began with -/
  func : Func
  status : Status

/-- All tasks by their numbers, and what they have together -/
structure Tasks where
  world : World
  task : Nat → Option Task

def Tasks.set (a : Tasks) (n : Nat) (t : Task) : Tasks := { a with task := fun k => if k = n then some t else a.task k }

/-- The task with this number has these results, or it was stopped, and then they are zeros. -/
def Tasks.gave (a : Tasks) (m : Module) (f : Func) (run : Nat) (results : Array Value) : Prop :=
  a.task run = some ⟨m, f, .over results⟩ ∨ results = f.results.map m.zero

/-- The same for all parts, in their order -/
inductive Tasks.Gave (a : Tasks) (m : Module) : List Func → List (Array Value) → Prop where
  | nil : a.Gave m [] []
  | cons : a.gave m f run results → a.Gave m fs all → a.Gave m (f :: fs) (results :: all)

/-- One thing that happens. **Nothing here says that a value has the right type, but where it comes from outside.** -/
inductive Move : Tasks → Tasks → Prop where
  /-- Whatever the engine does to the world: it opens and closes scopes, sets states, takes changes back, loads a version. -/
  | engine : Grows a.world w → WorldGood w → Move a { a with world := w }
  /-- A function of a loaded version starts, with inputs from outside of the right types. -/
  | begin {k : Nat} : m.check = true → PlacesGood m a.world places → m.funcs[k]? = some f → Fit m a.world (f.takes m) inputs →
      Move a (a.set n ⟨m, f, .runs (f.begin inputs steps a.world places)⟩)
  /-- A `Single` that waits starts its function. -/
  | beginSingle {k : Nat} : a.task caller = some ⟨m, g, .waits (.asks .Single k inputs) s⟩ → m.startFunc k = some f →
      Move a (a.set n ⟨m, f, .runs (f.begin inputs steps a.world s.places)⟩)
  /-- A `Together` that waits starts one of its functions, with its part of the inputs. -/
  | beginPart {k : Nat} : a.task caller = some ⟨m, g, .waits (.asks .Together k inputs) s⟩ →
      m.groupFuncs k = some (before ++ f :: after) → first = (before.map (·.takes m)).toArray.flatten.size →
      Move a (a.set n ⟨m, f, .runs (f.begin (inputs.extract first (first + (f.takes m).size)) steps a.world s.places)⟩)
  /-- One instruction -/
  | step : a.task n = some ⟨m, f, .runs s⟩ → m.step { s with world := a.world } = .ok s' →
      Move a { a.set n ⟨m, f, .runs s'⟩ with world := s'.world }
  | over : a.task n = some ⟨m, f, .runs s⟩ → m.step { s with world := a.world } = .error (.done results w) →
      Move a { a.set n ⟨m, f, .over results⟩ with world := w }
  | waits : a.task n = some ⟨m, f, .runs s⟩ → m.step { s with world := a.world } = .error (.rest what s') →
      Move a { a.set n ⟨m, f, .waits what s'⟩ with world := s'.world }
  /-- How many steps it may still take: all of them again after a pause, or fewer when its event used them up -/
  | steps : a.task n = some ⟨m, f, .runs s⟩ → Move a (a.set n ⟨m, f, .runs { s with steps }⟩)
  /-- At any time, whether it runs or waits -/
  | stop : a.task n = some ⟨m, f, status⟩ → Move a (a.set n ⟨m, f, .stopped⟩)
  /-- After `Close` and `Undo`, once the engine did its part -/
  | goOn : a.task n = some ⟨m, f, .waits what s⟩ → (∀ op k inputs, what ≠ .asks op k inputs) →
      Move a (a.set n ⟨m, f, .runs s⟩)
  /-- An answer from outside, the scope of an `Open`, or nothing for a `Forget`: of the right types -/
  | answer : a.task n = some ⟨m, f, .waits what s⟩ → s.func.code[s.pc]? = some i → m.row i = some row →
      Fit m a.world row.results results → s.answer m results = some s' → Move a (a.set n ⟨m, f, .runs s'⟩)
  /-- The results of a run go to a `Single` that waits, also to one that didn't start it. **It has to be the same version.** -/
  | pass : a.task caller = some ⟨m, g, .waits (.asks .Single k inputs) s⟩ → m.startFunc k = some f →
      a.task run = some ⟨m, f, .over results⟩ → s.answer m results = some s' →
      Move a (a.set caller ⟨m, g, .runs s'⟩)
  /-- The results of all parts, with zeros for those that were stopped -/
  | join : a.task caller = some ⟨m, g, .waits (.asks .Together k inputs) s⟩ → m.groupFuncs k = some fs →
      a.Gave m fs results → s.answer m results.toArray.flatten = some s' → Move a (a.set caller ⟨m, g, .runs s'⟩)

/-- Any number of moves -/
inductive Moves : Tasks → Tasks → Prop where
  | none : Moves a a
  | more : Moves a b → Move b c → Moves a c

/-! ## What stays true -/

variable {m : Module} {last : Last} {s s' : State} {w w' : World} {f : Func} {a b : Tasks}

def TaskGood (w : World) (t : Task) : Prop :=
  t.mod.check = true ∧ match t.status with
  | .runs s => Good t.mod ⟨t.func.results, w⟩ { s with world := w }
  | .waits what s => Good t.mod ⟨t.func.results, w⟩ { s with world := w } ∧ Asking t.mod { s with world := w } what
  | .over results => Results t.mod w t.func.results results
  | .stopped => True

structure Tasks.Good (a : Tasks) : Prop where
  world : WorldGood a.world
  tasks : ∀ (n : Nat) t, a.task n = some t → TaskGood a.world t

theorem TaskGood.grow (h : TaskGood w t) (gr : Grows w w') (hw : WorldGood w') : TaskGood w' t := by
  obtain ⟨hm, h⟩ := h
  refine ⟨hm, ?_⟩
  obtain ⟨m, f, status⟩ := t
  cases status with
  | runs s => exact Good.grow h gr hw
  | waits what s => exact ⟨Good.grow h.1 gr hw, h.2.grow gr⟩
  | over results => exact Results.grow gr h
  | stopped => trivial

/-- One task changes, and the world grows. -/
theorem Tasks.Good.set (h : a.Good) (gr : Grows a.world w) (hw : WorldGood w) (ht : TaskGood w t) :
    Tasks.Good { a.set n t with world := w } := by
  refine ⟨hw, fun k x hx => ?_⟩
  simp only [Tasks.set] at hx
  split at hx
  · cases hx; exact ht
  · exact (h.tasks k x hx).grow gr hw

theorem Good.places (h : Good m last s) : PlacesGood m s.world s.places := by
  obtain ⟨_, _, h⟩ := h; exact h.places

theorem mapM_each {g : α → Option β} : ∀ {xs : List α} {ys : List β}, xs.mapM g = some ys → ∀ y ∈ ys, ∃ x ∈ xs, g x = some y
  | [], ys, h, y, hy => by simp at h; subst h; cases hy
  | x :: xs, ys, h, y, hy => by
    simp only [List.mapM_cons, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨y', h1, ys', h2, h3⟩ := h
    cases h3
    rcases List.mem_cons.mp hy with e | hy
    · exact ⟨x, .head _, e ▸ h1⟩
    · obtain ⟨x, hx, e⟩ := mapM_each h2 y hy
      exact ⟨x, .tail _ hx, e⟩

theorem group_good (hm : m.check = true) (h : m.groupFuncs k = some fs) : ∀ f ∈ fs, m.checkFunc f = true := by
  obtain ⟨x, _, h⟩ := Option.bind_eq_some_iff.mp h
  intro f hf
  obtain ⟨j, _, h⟩ := mapM_each h f hf
  exact func_good hm h

theorem results_known (hf : m.checkFunc f = true) : ∀ t ∈ f.results, (m.ty t).isSome = true := by
  simp only [Module.checkFunc, Module.checkShape, Bool.and_eq_true] at hf
  exact Array.all_eq_true_iff_forall_mem.mp hf.1.1.1.1.1.1.1.2

theorem zeros_fit (h : ∀ t ∈ types, (m.ty t).isSome = true) : Results m w types (types.map m.zero) := by
  refine ⟨by simp, fun j v hv => ?_⟩
  simp only [Array.getElem?_map, Option.map_eq_some_iff] at hv
  obtain ⟨t, hj, e⟩ := hv
  obtain ⟨type, hty⟩ := Option.isSome_iff_exists.mp (h t (Array.mem_of_getElem? hj))
  exact ⟨type, by simp [hj, hty], e ▸ zero_has hty⟩

theorem Fit.append (h : Fit m w ts xs) (h' : Fit m w us ys) : Fit m w (ts ++ us) (xs ++ ys) := by
  refine ⟨by simp [h.1, h'.1], fun j v hv => ?_⟩
  rw [Array.getElem?_append] at hv ⊢
  rw [h.1] at hv
  split at hv
  · next e => simp only [e, ite_true]; exact h.2 j v hv
  · next e => simp only [e, ite_false]; exact h'.2 _ v hv

/-- The inputs of one part, out of those of all -/
theorem Fit.middle (h : Fit m w (ts ++ us ++ vs) xs) : Fit m w us (xs.extract ts.size (ts.size + us.size)) := by
  have hsize := h.1
  simp only [Array.size_append] at hsize
  refine ⟨by rw [Array.size_extract]; omega, fun j v hv => ?_⟩
  have hv' := hv
  rw [Array.getElem?_extract] at hv
  split at hv
  · next hlt =>
    obtain ⟨type, ht, h⟩ := h.2 _ v hv
    refine ⟨type, ?_, h⟩
    rw [Array.getElem?_append, Array.getElem?_append] at ht
    simp only [Array.size_append] at ht
    rw [ite_eq_left (by omega), ite_eq_right (by omega)] at ht
    rwa [show ts.size + j - ts.size = j by omega] at ht
  · cases hv

theorem flat_append {xs ys : List (Array α)} : (xs ++ ys).toArray.flatten = xs.toArray.flatten ++ ys.toArray.flatten := by
  apply Array.toList_inj.mp; simp

theorem flat_cons {x : Array α} {xs : List (Array α)} : (x :: xs).toArray.flatten = x ++ xs.toArray.flatten := by
  apply Array.toList_inj.mp; simp

theorem parts_fit (ha : a.Good) (hf : ∀ f ∈ fs, m.checkFunc f = true) (h : a.Gave m fs results) :
    Fit m a.world (fs.map (·.gives m)).toArray.flatten results.toArray.flatten := by
  induction h with
  | nil => exact ⟨by simp, fun j v hv => by simp at hv⟩
  | @cons f run result fs all h _ ih =>
    rw [List.map_cons, flat_cons, flat_cons]
    refine Fit.append ?_ (ih fun f hf' => hf f (.tail _ hf'))
    rcases h with h | h
    · exact Results.fit (ha.tasks _ _ h).2
    · rw [h]; exact (zeros_fit (results_known (hf f (.head _)))).fit

theorem asked_row (h : Asking m s (.asks op k inputs)) (hi : s.func.code[s.pc]? = some i) (hr : m.row i = some row) :
    i.op = op ∧ i.at = k ∧ Fit m s.world row.inputs inputs := by
  obtain ⟨i', row', h1, h2, h3, h4, h5⟩ := h
  rw [hi] at h1; cases h1
  rw [hr] at h4; cases h4
  exact ⟨h2, h3, h5⟩

theorem goes_on {last : Last} (hg : Good m last { s with world := w }) (h : s.answer m results = some s')
    (hr : ∀ i row, s.func.code[s.pc]? = some i → m.row i = some row → Fit m w row.results results) :
    Good m last { s' with world := w } := by
  refine answer_good (results := results) hg ?_ hr
  simp only [State.answer, Option.bind_eq_bind, Option.bind_eq_some_iff] at h ⊢
  obtain ⟨i, hi, row, hrow, h⟩ := h
  refine ⟨i, hi, row, hrow, ?_⟩
  split at h
  · next e => cases h; simp [e]
  · cases h

/-- **Whatever happens, every task stays good**, in whatever version it runs. -/
theorem move_good (h : a.Good) (hs : Move a b) : b.Good := by
  cases hs with
  | engine gr hw => exact ⟨hw, fun n t ht => (h.tasks n t ht).grow gr hw⟩
  | begin hm hp hf hi => exact h.set Grows.rfl h.world ⟨hm, begin_good (func_good hm hf) h.world hp hi⟩
  | beginSingle hc hf =>
    obtain ⟨hm, hg, i, row, h1, h2, h3, h4, h5⟩ := h.tasks _ _ hc
    refine h.set Grows.rfl h.world ⟨hm, begin_good (startFunc_good hm hf) h.world hg.places ?_⟩
    simp only [Module.row, h2, h3, show Module.startFunc _ _ = _ from hf, Option.map_some, Option.some.injEq] at h4
    subst h4; exact h5
  | beginPart hc hf hn =>
    obtain ⟨hm, hg, i, row, h1, h2, h3, h4, h5⟩ := h.tasks _ _ hc
    refine h.set Grows.rfl h.world ⟨hm, begin_good (group_good hm hf _ (by simp)) h.world hg.places ?_⟩
    simp only [Module.row, h2, h3, show Module.groupFuncs _ _ = _ from hf, Option.map_some, Option.some.injEq] at h4
    subst h4 hn
    dsimp only at h5 ⊢
    rw [List.map_append, List.map_cons, flat_append, flat_cons, ← Array.append_assoc] at h5
    exact h5.middle
  | step ht hs =>
    obtain ⟨hm, hg⟩ := h.tasks _ _ ht
    have := step_good hm hg
    rw [hs] at this
    obtain ⟨st, hk, g⟩ := this
    exact h.set g.grows g.world ⟨hm, Good.grow ⟨st, hk, g⟩ Grows.rfl g.world⟩
  | over ht hs =>
    obtain ⟨hm, hg⟩ := h.tasks _ _ ht
    have := step_good hm hg
    rw [hs] at this
    exact h.set this.2.1 this.1 ⟨hm, this.2.2⟩
  | waits ht hs =>
    obtain ⟨hm, hg⟩ := h.tasks _ _ ht
    have := step_good hm hg
    rw [hs] at this
    obtain ⟨⟨st, hk, g⟩, hq⟩ := this
    exact h.set g.grows g.world ⟨hm, Good.grow ⟨st, hk, g⟩ Grows.rfl g.world, hq⟩
  | steps ht =>
    obtain ⟨hm, st, hk, g⟩ := h.tasks _ _ ht
    exact h.set Grows.rfl h.world ⟨hm, st, hk, g.steps _⟩
  | stop ht => exact h.set Grows.rfl h.world ⟨(h.tasks _ _ ht).1, trivial⟩
  | goOn ht _ => exact h.set Grows.rfl h.world ⟨(h.tasks _ _ ht).1, (h.tasks _ _ ht).2.1⟩
  | answer ht hi hr hf he =>
    obtain ⟨hm, hg, _⟩ := h.tasks _ _ ht
    refine h.set Grows.rfl h.world ⟨hm, goes_on hg he fun i' row' h1 h2 => ?_⟩
    rw [hi] at h1; cases h1
    rw [hr] at h2; cases h2
    exact hf
  | pass hc hf hr he =>
    obtain ⟨hm, hg, hq⟩ := h.tasks _ _ hc
    refine h.set Grows.rfl h.world ⟨hm, goes_on hg he fun i row h1 h2 => ?_⟩
    obtain ⟨e, e', _⟩ := asked_row hq h1 h2
    simp only [Module.row, e, e', show Module.startFunc _ _ = _ from hf, Option.map_some, Option.some.injEq] at h2
    exact h2 ▸ Results.fit (h.tasks _ _ hr).2
  | join hc hf hp he =>
    obtain ⟨hm, hg, hq⟩ := h.tasks _ _ hc
    refine h.set Grows.rfl h.world ⟨hm, goes_on hg he fun i row h1 h2 => ?_⟩
    obtain ⟨e, e', _⟩ := asked_row hq h1 h2
    simp only [Module.row, e, e', show Module.groupFuncs _ _ = _ from hf, Option.map_some, Option.some.injEq] at h2
    exact h2 ▸ parts_fit h (group_good hm hf) hp

/-! ## The theorem -/

/-- An app that just started: no version, no task -/
def Tasks.new : Tasks := { world := {}, task := fun _ => none }

theorem moves_good (h : Moves .new a) : a.Good := by
  generalize e : Tasks.new = z at h
  induction h with
  | none => subst e; exact ⟨new_good, fun _ _ h => by cases h⟩
  | more _ hs ih => exact move_good ih hs

/-- **No task ever ends in `wrong`**, however many others there are, whatever they change while it waits, whatever answers come,
and whatever versions the others run. -/
theorem never_wrong_tasks (h : Moves .new a) (ht : a.task n = some ⟨m, f, .runs s⟩) :
    m.step { s with world := a.world } ≠ .error .wrong := by
  intro e
  obtain ⟨hm, hg⟩ := (moves_good h).tasks _ _ ht
  have := step_good hm hg
  rw [e] at this
  exact this

end Drip
