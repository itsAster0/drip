import Drip.Live.Screens
import Drip.Live.Clock

/-! What holds for `Staged`, whatever comes from outside and in whatever order. -/

namespace Drip.Live.Staged

open Timed (Goes Alive)

section
variable {a b c : Staged}

/-! ## Pages alone -/

/-- Someone gives an answer to this call, or did already. -/
def Heard (a : Staged) (n : Nat) : Prop := (∃ p ∈ a.pages, p.call = some n) ∨ ∃ x ∈ a.replies, x.1 = n

/-- `b` has other pages and is the same otherwise. Whoever could count on an answer still can. -/
structure Turns (a b : Staged) : Prop where
  timed : b.timed = a.timed
  asks : b.asks = a.asks
  heard : ∀ n, a.Heard n → b.Heard n

theorem Turns.rfl : Turns a a := ⟨Eq.refl _, Eq.refl _, fun _ h => h⟩

theorem Turns.trans (h : Turns a b) (h' : Turns b c) : Turns a c :=
  ⟨h'.timed.trans h.timed, h'.asks.trans h.asks, fun n hn => h'.heard n (h.heard n hn)⟩

/-- Two pages never share a number. -/
structure Fine (a : Staged) : Prop where
  nums : a.pages.Pairwise (·.num ≠ ·.num)
  old : ∀ p ∈ a.pages, p.num ≤ a.last

theorem Fine.same (h : a.Fine) (hp : p ∈ a.pages) (hq : q ∈ a.pages) (he : p.num = q.num) : p = q := by
  have := h.nums
  clear h
  generalize a.pages = l at *
  induction this with
  | nil => cases hp
  | cons hx _ ih =>
    rcases List.mem_cons.mp hp with rfl | hp' <;> rcases List.mem_cons.mp hq with rfl | hq'
    · rfl
    · exact absurd he (hx _ hq')
    · exact absurd he.symm (hx _ hp')
    · exact ih hp' hq'

theorem Fine.nodup (h : a.Fine) : a.pages.Nodup := h.nums.imp fun hne he => hne (congrArg Page.num he)

theorem close_good (h : a.Fine) (hp : p ∈ a.pages) (answer : Option Int) : (a.close p answer).Fine ∧ Turns a (a.close p answer) := by
  refine ⟨⟨h.nums.sublist List.filter_sublist, fun q hq => h.old q (List.mem_filter.mp hq).1⟩, rfl, rfl, fun n hn => ?_⟩
  rcases hn with ⟨q, hq, hc⟩ | ⟨x, hx, he⟩
  · by_cases he : q.num = p.num
    · have := h.same hq hp he
      subst this
      exact .inr ⟨(n, answer), by simp [close, hc], rfl⟩
    · exact .inl ⟨q, List.mem_filter.mpr ⟨hq, by simpa using he⟩, hc⟩
  · exact .inr ⟨x, List.mem_append.mpr (.inl hx), he⟩

theorem opens_good (h : a.Fine) (view : Nat) : (a.opens view).Fine ∧ Turns a (a.opens view) := by
  refine ⟨⟨?_, ?_⟩, rfl, rfl, fun n hn => ?_⟩
  · refine List.pairwise_append.mpr ⟨h.nums, by simp, fun p hp q hq he => ?_⟩
    have := h.old p hp
    rw [he, List.mem_singleton.mp hq] at this
    exact Nat.not_succ_le_self _ this
  · intro p hp
    rcases List.mem_append.mp hp with hp | hp
    · exact Nat.le_succ_of_le (h.old p hp)
    · rw [List.mem_singleton.mp hp]; exact Nat.le_refl _
  · rcases hn with ⟨p, hp, hc⟩ | hx
    · exact .inl ⟨p, List.mem_append.mpr (.inl hp), hc⟩
    · exact .inr hx

theorem closes_good (l : List Page) (h : a.Fine) (hl : ∀ p ∈ l, p ∈ a.pages) (hd : l.Nodup) :
    (l.foldl (·.close · none) a).Fine ∧ Turns a (l.foldl (·.close · none) a) := by
  induction l generalizing a with
  | nil => exact ⟨h, .rfl⟩
  | cons p rest ih =>
    have hp := hl p (by simp)
    have hc := close_good h hp none
    have := ih hc.1 (fun q hq => List.mem_filter.mpr ⟨hl q (by simp [hq]), by
      have hne : q ≠ p := fun e => (List.nodup_cons.mp hd).1 (e ▸ hq)
      simpa using fun e => hne (h.same (hl q (by simp [hq])) hp e)⟩) (List.nodup_cons.mp hd).2
    exact ⟨this.1, hc.2.trans this.2⟩

theorem back_good (h : a.Fine) (from_ : Nat) (answer : Option Int) : (a.back from_ answer).1.Fine ∧ Turns a (a.back from_ answer).1 := by
  unfold back
  split
  · next p hp =>
    split
    · refine close_good h ?_ answer
      split at hp
      · exact List.mem_of_getLast? hp
      · exact List.mem_of_find?_eq_some hp
    · exact ⟨h, .rfl⟩
  · exact ⟨h, .rfl⟩

/-- **`back` from a page that is gone closes nothing**, so a late answer never closes the page that is there by then. -/
theorem back_late (h : 0 < from_) (gone : ∀ p ∈ a.pages, p.num ≠ from_) (answer : Option Int) : a.back from_ answer = (a, []) := by
  unfold back
  have hn : from_ ≠ 0 := Nat.ne_of_gt h
  rw [ite_eq_right hn, List.find?_eq_none.mpr (by simpa using gone)]
  simp [hn]

theorem hears_good (h : a.Fine) (from_ : Nat) (told : Tells × Option Int) :
    (a.hears from_ told).1.Fine ∧ Turns a (a.hears from_ told).1 := by
  unfold hears
  simp only
  split
  · exact opens_good h _
  · have := closes_good a.pages.reverse h (fun p hp => List.mem_reverse.mp hp) (List.pairwise_reverse.mpr (h.nodup.imp Ne.symm))
    have ho := opens_good this.1 (told.2.getD 0).toNat
    exact ⟨ho.1, this.2.trans ho.2⟩
  · split
    · exact ⟨h, .rfl⟩
    · exact opens_good h _
  · exact back_good h _ _

theorem hearsAll_good (h : a.Fine) (from_ : Nat) (told : List (Tells × Option Int)) :
    (a.hearsAll from_ told).1.Fine ∧ Turns a (a.hearsAll from_ told).1 := by
  unfold hearsAll
  generalize ([] : List Out) = outs
  induction told generalizing a outs with
  | nil => exact ⟨h, .rfl⟩
  | cons t rest ih =>
    have h1 := hears_good h from_ t
    have h2 := ih h1.1 (outs ++ (a.hears from_ t).2)
    exact ⟨h2.1, h1.2.trans h2.2⟩

/-- Whoever asks a page can count on its answer. -/
theorem waits_good (h : a.Fine) (call : Nat) : (a.waits call).Fine ∧ (a.waits call).timed = a.timed ∧ (a.waits call).asks = call :: a.asks ∧
    (a.waits call).Heard call ∧ ∀ n, a.Heard n → (a.waits call).Heard n := by
  have late : ∀ n, a.Heard n → Heard { a with asks := call :: a.asks, replies := a.replies ++ [(call, none)] } n := by
    rintro n (hp | ⟨x, hx, he⟩)
    · exact .inl hp
    · exact .inr ⟨x, List.mem_append.mpr (.inl hx), he⟩
  have now : Heard { a with asks := call :: a.asks, replies := a.replies ++ [(call, none)] } call := .inr ⟨(call, none), by simp, rfl⟩
  unfold waits
  simp only
  split
  · next p hp =>
    split
    · next hc =>
      have hp := List.mem_of_getLast? hp
      refine ⟨⟨?_, ?_⟩, rfl, rfl, .inl ⟨{ p with call := some call }, ?_, rfl⟩, ?_⟩
      · refine List.pairwise_map.mpr (h.nums.imp fun hne => ?_)
        split <;> split <;> exact hne
      · intro q hq
        obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hq
        have := h.old x hx
        split <;> exact this
      · exact List.mem_map.mpr ⟨p, hp, by simp [hc]⟩
      · rintro n (⟨q, hq, hn⟩ | hx)
        · exact .inl ⟨q, List.mem_map.mpr ⟨q, hq, by simp [hn]⟩, hn⟩
        · exact .inr hx
    · exact ⟨⟨h.nums, h.old⟩, rfl, rfl, now, late⟩
  · exact ⟨⟨h.nums, h.old⟩, rfl, rfl, now, late⟩

/-! ## With the engine -/

end

/-- What an app with pages comes to, whatever happens to it from outside and whenever -/
inductive Lives : Staged → Prop where
  | begin (m : Module) : Lives (begin m)
  | turn : Lives a → a.turn = some (b, outs) → Lives b
  | step : Lives a → ∀ s, Lives (a.does (·.step s)).1
  | tick : Lives a → ∀ now, Lives (a.does fun x => (x.tick now, [])).1
  | online : Lives a → Lives (a.does fun x => (x.online, [])).1
  | load : Lives a → ∀ new now, Lives (a.does (·.load new now)).1
  | tap : Lives a → ∀ fn, Lives (a.tap fn).1
  | back : Lives a → Lives (a.back 0 none).1
  | find : Lives a → Lives a.find.1
  | paint : Lives a → Lives a.paint
  | shows : Lives a → Lives a.shows.1

variable {a b : Staged}

structure Holds (a : Staged) : Prop where
  alive : Alive a.timed
  fine : a.Fine
  asks : ∀ n ∈ a.asks, n < a.control.next
  heard : ∀ t ∈ a.control.tasks, ∀ n, t.wait = .call n → n ∈ a.asks → a.Heard n

/-- The engine goes on, and no call becomes one that this layer has to answer. -/
theorem Holds.goes (h : Holds a) (hb : Alive b.timed) (g : Goes a.timed b.timed) (fine : b.Fine) (asks : b.asks = a.asks)
    (heard : ∀ n, a.Heard n → b.Heard n) : Holds b := by
  obtain ⟨steps, he⟩ := g
  have after := (Timed.alive_reached h.alive).after steps
  rw [← he] at after
  refine ⟨hb, fine, fun n hn => Nat.lt_of_lt_of_le (h.asks n (asks ▸ hn)) after.next, fun t ht n hw hn => heard n ?_⟩
  rw [asks] at hn
  rcases after.calls t ht n hw with ⟨x, hx, hxw, _⟩ | hc
  · exact h.heard x hx n hxw hn
  · exact absurd (h.asks n hn) (Nat.not_lt_of_le hc)

theorem Holds.turns (h : Holds a) (fine : b.Fine) (t : Turns a b) : Holds b :=
  h.goes (t.timed ▸ h.alive) (t.timed ▸ .rfl) fine t.asks t.heard

theorem Holds.timed (h : Holds a) {x : Timed} (hx : Alive x) (g : Goes a.timed x) : Holds { a with timed := x } :=
  h.goes hx g ⟨h.fine.nums, h.fine.old⟩ rfl fun _ h => h

theorem Holds.waits (h : Holds a) (hc : call < a.control.next) : Holds (a.waits call) := by
  have hw := waits_good h.fine call
  generalize a.waits call = b at hw
  obtain ⟨fine, timed, asks, now, still⟩ := hw
  have hk : b.control = a.control := by unfold control; rw [timed]
  refine ⟨timed ▸ h.alive, fine, fun n hn => ?_, fun t ht n hw hn => ?_⟩
  · rw [hk]
    rw [asks] at hn
    rcases List.mem_cons.mp hn with rfl | hn
    · exact hc
    · exact h.asks n hn
  · rw [hk] at ht
    rw [asks] at hn
    rcases List.mem_cons.mp hn with rfl | hn
    · exact now
    · exact still n (h.heard t ht n hw hn)

/-- A call takes a number, so it's older than the engine after that. -/
theorem call_old (h : Holds a) (hr : a.control.running = some t) (hf : a.control.fetch t = some (.call r effect arg undo)) :
    a.control.next < (a.timed.step .go).1.engine.control.next := by
  have reached := Timed.alive_reached h.alive
  obtain ⟨steps, he⟩ := Timed.step_later a.timed .go
  have after := ((reached.run [.go]).after steps).next
  rw [show a.timed.engine.run [.go] = (a.timed.engine.step .go).1 from rfl] at after
  rw [he]
  refine Nat.lt_of_lt_of_le ?_ after
  show a.control.next < (plan a.timed.engine.control a.timed.engine.mem .go).control.next
  show a.control.next < (act a.control a.timed.engine.mem .go).control.next
  have next {k k' : Control} (hk : k'.next = k.next + 1) (t : Task) (outs : List Out) : k.next < (pause k' t outs).tidy.control.next := by
    have (p : Plan) : p.tidy.control.next = p.control.next := by unfold Plan.tidy; split <;> rfl
    rw [this]
    unfold pause
    split
    · exact hk ▸ Nat.lt_succ_self _
    · exact hk ▸ Nat.lt_succ_self _
  unfold act
  simp only [hr, hf, ite_true, exec]
  exact next (k := a.control) rfl _ _

theorem goes_holds (h : Holds a) (hr : a.control.running = some t) : Holds (a.goes t).1 := by
  have hs := h.alive.step .go
  have hg := Timed.step_goes a.timed .go
  have old {r effect arg undo} := call_old (r := r) (effect := effect) (arg := arg) (undo := undo) h hr
  unfold Staged.goes
  simp only
  generalize hx : a.timed.step .go = x at hs hg old ⊢
  split
  · exact h.goes hs hg ⟨h.fine.nums, h.fine.old⟩ rfl fun _ h => h
  · generalize (List.map _ _ ++ a.homes) = homes
    generalize (if (List.any x.2 _) = true then [] else _ : List (Tells × Option Int)) = told
    have h1 : Holds { a with timed := x.1, homes, told := [] } := h.goes hs hg ⟨h.fine.nums, h.fine.old⟩ rfl fun _ h => h
    have h2 := hearsAll_good h1.fine (a.home t.id) told
    have h3 := h1.turns h2.1 h2.2
    split
    · next r effect arg undo hi =>
      split
      · next he =>
        exact h3.waits (by unfold control; rw [h2.2.timed]; exact old hi)
      · exact h3
    · exact h3

theorem find_good (h : a.Fine) : a.find.1.Fine ∧ Turns a a.find.1 :=
  closes_good _ h (fun _ hp => (List.mem_filter.mp hp).1) (h.nodup.sublist List.filter_sublist)

/-- Pages with other numbers and calls than before aren't there after drawing, only other `reads`. -/
theorem paint_good (h : a.Fine) : a.paint.Fine ∧ Turns a a.paint := by
  unfold paint
  split
  · exact ⟨⟨h.nums, h.old⟩, rfl, rfl, fun _ h => h⟩
  · refine ⟨⟨?_, ?_⟩, rfl, rfl, ?_⟩
    · refine List.pairwise_map.mpr (h.nums.imp fun hne => ?_)
      split <;> split <;> exact hne
    · intro q hq
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hq
      have := h.old x hx
      split <;> exact this
    · rintro n (⟨q, hq, hn⟩ | hx)
      · refine .inl ⟨_, List.mem_map_of_mem hq, ?_⟩
        split <;> exact hn
      · exact .inr hx

theorem turn_holds (h : Holds a) (ht : a.turn = some (b, outs)) : Holds b := by
  have first {x : Staged × List Out} (he : some x = some (b, outs)) (hx : Holds x.1) : Holds b :=
    (show x.1 = b from congrArg Prod.fst (Option.some.inj he)) ▸ hx
  have other (he : (a.timed.turn.map fun (timed, outs) => (({ a with timed } : Staged), a.said outs)) = some (b, outs)) : Holds b := by
    cases hy : a.timed.turn with
    | none => rw [hy] at he; cases he
    | some y =>
      rw [hy] at he
      exact first he (h.timed (h.alive.turn hy) (Timed.turn_goes _ hy))
  unfold turn at ht
  simp only at ht
  split at ht
  · next t hr => exact first ht (goes_holds h hr)
  · split at ht
    · exact other ht
    · split at ht
      · exact first ht (h.timed (h.alive.step _) (Timed.step_goes _ _))
      · exact other ht

theorem holds (h : Lives a) : Holds a := by
  induction h with
  | begin m => exact ⟨.begin m, ⟨.nil, nofun⟩, nofun, fun _ _ _ _ => nofun⟩
  | turn _ ht ih => exact turn_holds ih ht
  | step _ s ih => exact ih.timed (ih.alive.step s) (Timed.step_goes _ s)
  | tick _ now ih => exact ih.timed (ih.alive.tick now) (Timed.tick_goes _ now)
  | online _ ih => exact ih.timed ih.alive.online (Timed.online_goes _)
  | load _ new now ih => exact ih.timed (ih.alive.load new now) (Timed.load_goes _ new now)
  | @tap a _ fn ih =>
    unfold tap
    simp only
    split
    · exact ih
    · have := ih.timed (ih.alive.step (.event 1 fn 0)) (Timed.step_goes _ _)
      split
      · exact this
      · exact this.turns ⟨this.fine.nums, this.fine.old⟩ ⟨rfl, rfl, fun _ h => h⟩
  | back _ ih => have := back_good ih.fine 0 none; exact ih.turns this.1 this.2
  | find _ ih => have := find_good ih.fine; exact ih.turns this.1 this.2
  | paint _ ih => have := paint_good ih.fine; exact ih.turns this.1 this.2
  | @shows a h ih =>
    clear h
    unfold shows
    generalize ([] : List Out) = outs
    generalize List.map _ _ = names
    induction names generalizing a outs with
    | nil => exact ih
    | cons name rest more =>
      simp only [List.foldl_cons]
      split
      · exact more ih _
      · exact more (ih.timed (ih.alive.shows 1 name _) (Timed.show_goes _ 1 name _)) _

/-- **All that holds for every order of steps holds with pages too.** -/
theorem lives_reached (h : Lives a) : Reached a.timed.engine := Timed.alive_reached (holds h).alive

/-- **Whoever asked a page is never forgotten**: when everything waits for the outside, the page for each task that waits for one is open. -/
theorem asker_has_page (h : Lives a) (rest : a.turn = none) (ht : t ∈ a.control.tasks) (hw : t.wait = .call n) (hn : n ∈ a.asks) :
    ∃ p ∈ a.pages, p.call = some n := by
  rcases (holds h).heard t ht n hw hn with hp | ⟨x, hx, he⟩
  · exact hp
  · -- Its answer is there, so it would go on.
    exfalso
    have hr : (a.reply t).isSome := by
      unfold reply
      rw [hw]
      exact List.find?_isSome.mpr ⟨x, hx, by simpa using he⟩
    have other (hs : a.timed.turn.isSome) :
        (a.timed.turn.map fun (timed, outs) => (({ a with timed } : Staged), a.said outs)) ≠ none := by
      cases hy : a.timed.turn <;> simp [hy] at hs ⊢
    unfold turn at rest
    simp only at rest
    split at rest
    · cases rest
    · next hrun =>
      split at rest
      · next ha =>
        refine other ?_ rest
        unfold Timed.turn
        simp only [show a.timed.engine.control.nextAfter.isSome = true from ha, Bool.or_true, ite_true, Option.isSome_some]
      · next ha =>
        split at rest
        · cases rest
        · next hf =>
          cases hq : a.control.tasks.find? fun t => t.ready || (a.reply t).isSome with
          | none =>
            have := List.find?_eq_none.mp hq t ht
            simp [hr] at this
          | some y =>
            rw [hq] at hf
            have hy : y.ready = true := by
              have := List.find?_some hq
              have hf : a.reply y = none := hf
              simpa [hf] using this
            refine other ?_ rest
            unfold Timed.turn
            simp only
            split
            · rfl
            · split
              · rfl
              · next hno => exact absurd hy (List.find?_eq_none.mp hno y (List.mem_of_find?_eq_some hq))

/-- **After drawing, no question is left that nobody waits for**, whatever stopped the one who asked. -/
theorem question_has_asker (hp : p ∈ a.find.1.pages) (hc : p.call = some n) :
    ∃ t ∈ a.control.tasks, t.wait = .call n := by
  have gone (l : List Page) (b : Staged) (h : p ∈ (l.foldl (·.close · none) b).pages) : p ∈ b.pages ∧ ∀ q ∈ l, p.num ≠ q.num := by
    induction l generalizing b with
    | nil => exact ⟨h, nofun⟩
    | cons q rest ih =>
      have := ih _ h
      have hm := List.mem_filter.mp this.1
      refine ⟨hm.1, fun x hx => ?_⟩
      rcases List.mem_cons.mp hx with rfl | hx
      · simpa using hm.2
      · exact this.2 x hx
  have hg := gone _ a hp
  have stays : a.stays p = true := by
    cases hs : a.stays p with
    | true => rfl
    | false => exact absurd rfl (hg.2 p (List.mem_filter.mpr ⟨hg.1, by simp [hs]⟩))
  simp only [Staged.stays, hc, Option.all_some, Bool.and_eq_true] at stays
  obtain ⟨t, ht, hw⟩ := List.any_eq_true.mp stays.2.1
  exact ⟨t, ht, by simpa using hw⟩

end Drip.Live.Staged
