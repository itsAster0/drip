import Drip.Live.Timed
import Drip.Live.Proof

/-! What holds for `Timed`, whatever comes from outside and in whatever order. -/

namespace Drip.Live.Timed

/-- From `a` the engine comes to `b` by its own steps. -/
def Goes (a b : Timed) : Prop := ∃ steps, b.engine = a.engine.run steps

theorem Goes.rfl : Goes a a := ⟨[], Eq.refl _⟩

theorem Goes.same (h : b.engine = a.engine) : Goes a b := ⟨[], h⟩

theorem Goes.trans (h : Goes a b) (h' : Goes b c) : Goes a c := by
  obtain ⟨one, h⟩ := h
  obtain ⟨two, h'⟩ := h'
  exact ⟨one ++ two, by rw [h', h]; simp [Engine.run]⟩

theorem Goes.fold {f : Timed → α → Timed} (h : ∀ a x, Goes a (f a x)) (l : List α) (a : Timed) : Goes a (l.foldl f a) := by
  induction l generalizing a with
  | nil => exact .rfl
  | cons x rest ih => exact (h a x).trans (ih _)

theorem jitter_engine (a : Timed) (jitter : UInt64) : { a with jitter }.engine = a.engine := rfl

theorem rolls_engine (a : Timed) : a.rolls.engine = a.engine := jitter_engine a _

-- Lean would count up to the large number in it.
seal rolls

theorem keep_engine (a : Timed) (p : Place) : (a.keep p).engine = a.engine := rfl

theorem touch_engine (a : Timed) (t : Touch) : (a.touch t).engine = a.engine := by unfold touch; split <;> rfl

theorem touchAll_engine (ts : List Touch) (a : Timed) : (a.touchAll ts).engine = a.engine := by
  induction ts generalizing a with
  | nil => rfl
  | cons t rest ih => exact (ih _).trans (touch_engine a t)

theorem touchSources_engine (a : Timed) : a.touchSources.engine = a.engine := touchAll_engine _ _

theorem put_goes (a : Timed) (scope name : Nat) (n : Int) : Goes a (a.put scope name n) := ⟨[.put scope name n], rfl⟩

seal put

/-- **After a failure it waits at least half of the full wait, and never longer than that.** -/
theorem delay_between (a : Timed) (tries : Nat) : wait tries / 2 ≤ a.delay tries ∧ a.delay tries ≤ wait tries := by
  have h : 0 ≤ wait tries := by unfold wait; omega
  unfold delay
  generalize wait tries = full at *
  have h1 := Int.emod_nonneg (a.bits.toNat : Int) (b := full - full / 2 + 1) (by omega)
  have h2 := Int.emod_lt_of_pos (a.bits.toNat : Int) (b := full - full / 2 + 1) (by omega)
  simp only
  omega

theorem arrives_goes (a : Timed) (scope : Nat) (s : Source) : Goes a (a.arrives scope s) := by
  unfold arrives
  refine (Goes.same ?_).trans ((put_goes _ _ _ _).trans (put_goes _ _ _ _))
  exact (keep_engine _ _).trans (by split <;> simp only [rolls_engine])

theorem fetched_goes (a : Timed) (k : Control) (t : Task) (how : End) : Goes a (a.fetched k t how) := by
  unfold fetched
  simp only
  split
  · exact .rfl
  · next s _ =>
    split
    · exact .rfl
    · have h : Goes a { (a.put (t.scopes.headD 0) s.loading 0).touch { scope := t.scopes.headD 0, name := s.name } with crowded := true } :=
        (put_goes a _ s.loading 0).trans (.same (touch_engine _ _))
      split
      · exact h
      · split
        · exact h.trans (arrives_goes _ _ _)
        · exact h.trans (.same ((keep_engine _ _).trans (rolls_engine _)))

theorem begins_engine (a : Timed) (scope kind : Nat) : (a.begins scope kind).engine = a.engine := rfl

theorem hear_goes (k : Control) (a : Timed) (o : Out) : Goes a (hear k a o) := by
  unfold hear
  split
  · split
    · refine Goes.trans ?_ (fetched_goes _ _ _ _)
      split
      · split <;> exact .same rfl
      · exact .rfl
    · exact .rfl
  · split
    · exact .same (touchAll_engine _ _)
    · exact .rfl
  · exact .rfl

/-- What this layer makes of a step comes after it. -/
theorem step_later (a : Timed) (s : Step) : Goes { a with engine := (a.engine.step s).1 } (a.step s).1 := by
  unfold step
  refine Goes.trans ?_ (Goes.same rfl)
  refine Goes.trans ?_ (Goes.fold (hear_goes _) _ _)
  refine Goes.trans (Goes.same (touchAll_engine _ _)) (Goes.fold (fun b x => ?_) _ _)
  exact .same (touch_engine _ _)

theorem step_goes (a : Timed) (s : Step) : Goes a (a.step s).1 :=
  Goes.trans (b := { a with engine := (a.engine.step s).1 }) ⟨[s], rfl⟩ (step_later a s)

/-- What the outside hears comes from the engine alone. -/
theorem step_outs (a : Timed) (s : Step) : (a.step s).2 = (a.engine.step s).2 := rfl

seal step

theorem letGo_goes (a : Timed) (scope : Nat) (s : Source) : Goes a (a.letGo scope s) := by
  unfold letGo
  split
  · exact (put_goes _ _ _ _).trans (put_goes _ _ _ _)
  · exact .rfl

theorem says_goes (a : Timed) (scope : Nat) (s : Source) : Goes a (a.says scope s) := by
  unfold says
  split
  · exact .rfl
  · exact put_goes _ _ _ _

theorem expects_engine (a : Timed) (scope : Nat) (s : Source) : (a.expects scope s).engine = a.engine := by
  have fold (l : List Nat) (b : Timed) : (l.foldl (fun b time => b.by_ (a.after scope s time)) b).engine = b.engine := by
    induction l generalizing b with
    | nil => rfl
    | cons x rest ih => exact ih _
  unfold expects
  simp only
  split
  · split <;> rfl
  · rw [fold]; split <;> rfl

theorem given_goes (a : Timed) (scope : Nat) (s : Source) : Goes a (a.given scope s).1 := by
  have h : Goes a (if (a.run scope s).isSome && !(a.run scope s).any a.engine.control.waited then a.step (.cancel scope s.name)
      else (a, [])).1 := by
    split
    · exact step_goes _ _
    · exact .rfl
  unfold given
  simp only
  split
  · exact h
  · exact h.trans (put_goes _ _ _ _)

theorem fetches_goes (a : Timed) (scope : Nat) (s : Source) : Goes a (a.fetches scope s).1 := by
  unfold fetches
  simp only
  split
  · split
    · exact .rfl
    · exact put_goes _ _ _ _
  · split
    · exact Goes.trans (.same rfl) (step_goes _ _)
    · exact .rfl

theorem look_goes (a : Timed) (t : Touch) : Goes a (a.look t).1 := by
  unfold look
  split
  · exact .rfl
  · next s _ =>
    refine ((letGo_goes a t.scope s).trans (says_goes _ t.scope s)).trans ?_
    generalize (a.letGo t.scope s).says t.scope s = b
    simp only
    split
    · exact given_goes _ _ _
    · refine Goes.trans ?_ (fetches_goes _ _ _)
      refine .same ((expects_engine _ _ _).trans ?_)
      split <;> rfl

theorem turn_goes (a : Timed) (h : a.turn = some (b, outs)) : Goes a b := by
  have first {x : Timed × List Out} (h : some x = some (b, outs)) (g : Goes a x.1) : Goes a b :=
    (show x.1 = b from congrArg Prod.fst (Option.some.inj h)) ▸ g
  unfold turn at h
  simp only at h
  split at h
  · exact first h (step_goes _ _)
  · split at h
    · exact first h (step_goes _ _)
    · split at h
      · exact first h (Goes.trans (.same rfl) (step_goes _ _))
      · split at h
        · exact first h (Goes.trans (.same rfl) (look_goes _ _))
        · split at h
          · exact first h ((Goes.trans (b := { a with crowded := false }) (.same rfl) (step_goes _ (.forget kept a.byHand))).trans (.same rfl))
          · cases h

theorem tick_goes (a : Timed) (now : Int) : Goes a (a.tick now) := by
  unfold tick
  simp only
  split
  · exact .same (touchSources_engine _)
  · exact .same rfl

theorem online_goes (a : Timed) : Goes a a.online := .same (touchSources_engine _)

theorem holds_goes (a : Timed) (scope : Nat) (seen : Seen) : Goes a (a.holds scope seen) := by
  unfold holds
  split
  · split
    · exact .rfl
    · exact step_goes _ _
  · exact .rfl

theorem show_goes (a : Timed) (scope name : Nat) (seen : Seen) : Goes a (a.show_ scope name seen).1 := by
  unfold show_
  split
  · exact .rfl
  · refine Goes.trans (Goes.trans (b := a.keep { a.place scope name with seen }) (.same rfl) (holds_goes _ scope seen)) ?_
    generalize (a.keep { a.place scope name with seen }).holds scope seen = c
    simp only
    split
    · exact .rfl
    · split
      · exact .same (touch_engine _ _)
      · refine Goes.trans (.same ?_) (step_goes _ _)
        exact touch_engine _ _

theorem load_goes (a : Timed) (new : Module) (now : Bool) : Goes a (a.load new now).1 := by
  unfold load
  simp only
  split
  · exact step_goes _ _
  · refine Goes.trans ?_ (.same (touchSources_engine _))
    refine Goes.trans ?_ (foldsnd _ _ _)
    refine Goes.trans ?_ (Goes.fold (fun b s => .same (begins_engine b _ _)) _ _)
    exact (step_goes a (.load new now)).trans (.same rfl)
where
  foldsnd (l : List (Nat × Source)) (a : Timed) (outs : List Out) :
      Goes a (l.foldl (fun (x : Timed × List Out) (y : Nat × Source) => match x, y with
        | (a, outs), (scope, s) => match a.step (.cancel scope s.name) with
          | (b, more) => (b.put scope s.loading 1, outs ++ more)) (a, outs)).1 := by
    induction l generalizing a outs with
    | nil => exact .rfl
    | cons x rest ih => exact ((step_goes _ _).trans (put_goes _ _ _ _)).trans (ih _ _)

/-- What an app comes to, whatever happens to it from outside and whenever -/
inductive Alive : Timed → Prop where
  | begin (m : Module) : Alive (begin m)
  | turn : Alive a → a.turn = some (b, outs) → Alive b
  | step : Alive a → ∀ s, Alive (a.step s).1
  | tick : Alive a → ∀ now, Alive (a.tick now)
  | online : Alive a → Alive a.online
  | shows : Alive a → ∀ scope name seen, Alive (a.show_ scope name seen).1
  | load : Alive a → ∀ new now, Alive (a.load new now).1

/-- **All that holds for every order of steps holds with the time too**, because the engine does nothing by itself but such steps. -/
theorem alive_reached (h : Alive a) : Reached a.engine := by
  have go {a b : Timed} (h : Reached a.engine) (g : Goes a b) : Reached b.engine := by
    obtain ⟨steps, g⟩ := g
    exact g ▸ h.run steps
  induction h with
  | begin m => exact ⟨m, [], rfl⟩
  | turn _ h ih => exact go ih (turn_goes _ h)
  | step _ s ih => exact go ih (step_goes _ s)
  | tick _ now ih => exact go ih (tick_goes _ now)
  | online _ ih => exact go ih (online_goes _)
  | shows _ scope name seen ih => exact go ih (show_goes _ scope name seen)
  | load _ new now ih => exact go ih (load_goes _ new now)

/-- **An `on` never runs twice at once in one scope**, whether an `after` or an `every` starts it. -/
theorem one_on (h : Alive a) (hx : x ∈ a.engine.control.all) (hy : y ∈ a.engine.control.all) (jx : x.job = .on name)
    (jy : y.job = .on name) (scope : x.scopes = y.scopes) : x = y :=
  one_run (alive_reached h) hx hy (by simp [jx, Job.key]) (by rw [jx, jy]) scope

/-! ## When a fetch begins that no script asked for -/

theorem place_is (a : Timed) (scope name : Nat) : (a.place scope name).scope = scope ∧ (a.place scope name).name = name := by
  unfold place
  cases h : a.places.find? fun p => p.scope = scope && p.name = name with
  | none => exact ⟨rfl, rfl⟩
  | some p => simpa using List.find?_some h

theorem keep_place (a : Timed) (p : Place) : (a.keep p).place p.scope p.name = p := by simp [keep, place]

theorem put_places (a : Timed) (scope name : Nat) (n : Int) : (a.put scope name n).places = a.places ∧ (a.put scope name n).now = a.now := by
  unfold put; exact ⟨rfl, rfl⟩

theorem letGo_places (a : Timed) (scope : Nat) (s : Source) :
    (a.letGo scope s).places = a.places ∧ (a.letGo scope s).now = a.now := by
  unfold letGo
  split
  · exact ⟨(put_places _ _ _ _).1.trans (put_places _ _ _ _).1, (put_places _ _ _ _).2.trans (put_places _ _ _ _).2⟩
  · exact ⟨rfl, rfl⟩

theorem says_places (a : Timed) (scope : Nat) (s : Source) :
    (a.says scope s).places = a.places ∧ (a.says scope s).now = a.now := by
  unfold says
  split
  · exact ⟨rfl, rfl⟩
  · exact put_places _ _ _ _

theorem expects_places (a : Timed) (scope : Nat) (s : Source) :
    (a.expects scope s).places = a.places ∧ (a.expects scope s).now = a.now := by
  have fold (l : List Nat) (b : Timed) : (l.foldl (fun b time => b.by_ (a.after scope s time)) b).places = b.places ∧
      (l.foldl (fun b time => b.by_ (a.after scope s time)) b).now = b.now := by
    induction l generalizing b with
    | nil => exact ⟨rfl, rfl⟩
    | cons x rest ih => exact ih _
  unfold expects
  simp only
  split
  · split <;> exact ⟨rfl, rfl⟩
  · rw [(fold _ _).1, (fold _ _).2]; split <;> exact ⟨rfl, rfl⟩

theorem cancel_begins (a : Timed) (scope name : Nat) : .began n v ∉ (a.step (.cancel scope name)).2 := by
  rw [step_outs]
  show .began n v ∉ (act a.engine.control a.engine.mem (.cancel scope name)).outs
  unfold act
  split
  · simp
  · simp only [Control.own, Plan.tidy]
    have : .began n v ∉ (a.engine.control.cancel scope name).outs := by
      intro h
      obtain ⟨t, _, h⟩ := List.mem_flatMap.mp h
      unfold Task.stopped at h
      split at h <;> simp at h
    split <;> exact this

/-- **The engine fetches by itself only what somebody sees right now**, that has nothing or something old, and that has waited long
enough after a failure. Only a fetch that a new version stopped begins again without that. -/
theorem look_begins {a : Timed} (h : .began n v ∈ (a.look t).2) : ∃ s, a.source t.scope t.name = some s ∧
    let b := (a.letGo t.scope s).says t.scope s
    b.isLoading t.scope s = true ∨
      (a.place t.scope s.name).seen = .now ∧ (a.place t.scope s.name).again ≤ a.now ∧ (b.updated t.scope s = 0 ∨ b.isOld t.scope s = true) := by
  unfold look at h
  split at h
  · cases h
  · next s hs =>
    refine ⟨s, hs, ?_⟩
    have hp : ((a.letGo t.scope s).says t.scope s).places = a.places := (says_places _ _ _).1.trans (letGo_places _ _ _).1
    have hn : ((a.letGo t.scope s).says t.scope s).now = a.now := (says_places _ _ _).2.trans (letGo_places _ _ _).2
    generalize (a.letGo t.scope s).says t.scope s = b at *
    simp only at h ⊢
    split at h
    · -- What a test said is never fetched.
      unfold given at h
      simp only at h
      split at h
      · exact absurd h (cancel_begins _ _ _)
      · cases h
    · -- What is remembered about `expire()` changes nothing here.
      have hb : (a.place t.scope s.name) = b.place t.scope s.name := by unfold place; rw [hp]
      rw [hb, ← hn]
      generalize hc : (if (t.old && (b.run t.scope s).isSome) = true then b.keep _ else b : Timed) = c at h
      have same : c.engine = b.engine ∧ c.now = b.now ∧ (c.place t.scope s.name).seen = (b.place t.scope s.name).seen ∧
          (c.place t.scope s.name).again = (b.place t.scope s.name).again := by
        subst hc
        split
        · have hi := place_is b t.scope s.name
          generalize b.place t.scope s.name = p at hi ⊢
          generalize he : ({ p with expired := _ } : Place) = q
          have hq : q.scope = p.scope ∧ q.name = p.name ∧ q.seen = p.seen ∧ q.again = p.again := by rw [← he]; exact ⟨rfl, rfl, rfl, rfl⟩
          have hk := keep_place b q
          rw [hq.1, hq.2.1, hi.1, hi.2] at hk
          rw [hk]
          exact ⟨rfl, rfl, hq.2.2.1, hq.2.2.2⟩
        · exact ⟨rfl, rfl, rfl, rfl⟩
      have he := expects_engine c t.scope s
      have hq := expects_places c t.scope s
      have hd : (c.expects t.scope s).place t.scope s.name = c.place t.scope s.name := by unfold place; rw [hq.1]
      generalize c.expects t.scope s = d at *
      unfold fetches at h
      simp only at h
      split at h
      · cases h
      · split at h
        · next hw =>
          simp only [isLoading, wants, updated, isOld, he, hd, hq.2, same.1, same.2.1, same.2.2.1, same.2.2.2, Bool.or_eq_true,
            Bool.and_eq_true, decide_eq_true_eq] at hw ⊢
          rcases hw with hw | ⟨⟨h1, h2⟩, h3⟩
          · exact .inl hw
          · exact .inr ⟨h1, h3, h2⟩
        · cases h

end Drip.Live.Timed
