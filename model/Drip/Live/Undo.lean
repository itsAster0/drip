import Drip.Live

/-! What a failure leaves behind.

**The state is always what the writes make that weren't taken back**, each after the one before it: one that sets a cell, and one that
adds to what is there by then. `Log` is a list of all writes that nobody took back, and it's here for the proof only: the engine has just
the notes. `state_is_history` says it for every order of steps, cleanup included. -/

namespace Drip.Live

/-- `owner` is the task and its part, until the task is over and its writes are final. -/
structure Write where
  owner : Option (Nat × Nat)
  cell : Cell
  what : What
  /-- The event that wrote it. This never changes. None wrote the first values. -/
  event : Option Nat

/-- Newest first -/
abbrev Log := List Write

/-- What these writes make of a value in the cell -/
def gives (c : Cell) : Log → Val → Val
  | [], v => v
  | w :: rest, v => if w.cell = c then w.what.on (gives c rest v) else gives c rest v

/-- What is in the cell after all of them. It starts as zero. -/
def last (c : Cell) (log : Log) : Val := gives c log (.num 0)

/-- Not one of the writes that `taken` picks -/
def Write.stays (taken : Nat → Nat → Bool) (w : Write) : Bool :=
  match w.owner with
  | some (task, part) => !taken task part
  | none => true

def Write.settle (task : Nat) (w : Write) : Write :=
  if w.owner.any (·.1 = task) then { w with owner := none } else w

def Write.give (task to part : Nat) (w : Write) : Write :=
  match w.owner with
  | some (x, _) => if x = task then { w with owner := some (to, part) } else w
  | none => w

/-- Nobody can change the cell by taking something back: all writes are final, down to the first one that sets it. -/
def firm (c : Cell) : Log → Bool
  | [] => true
  | w :: rest => if w.cell = c then w.owner.isNone && (w.what.more.isNone || firm c rest) else firm c rest

/-- Some task can still change it that way. -/
def held (c : Cell) (log : Log) : Bool := !firm c log

/-- `event` is the one that goes on in this step. -/
def Op.log (event : Nat) (log : Log) : Op → Log
  | .write task part c w => ⟨some (task, part), c, w, some event⟩ :: log
  | .make => log
  | .back task part => log.filter (·.stays fun t p => t = task && part ≤ p)
  | .settle task => log.map (·.settle task)
  | .give task to part => log.map (·.give task to part)
  | .keep which => log.filter (·.cell.kept which)
  | .first scope name n => if held (.slot scope name) log then log else ⟨none, .slot scope name, .set (.num n), none⟩ :: log

/-! ## Values -/

theorem plus_plus (v : Val) (a b : Int) : (v.plus a).plus b = v.plus (a + b) := by
  cases v <;> simp [Val.plus, Int.add_assoc]

theorem more_none {w : What} (h : w.more = none) (u v : Val) : w.on u = w.on v := by
  cases w with
  | set => rfl
  | add => simp [What.more] at h

theorem gives_append (a b : Log) (v : Val) : gives c (a ++ b) v = gives c a (gives c b v) := by
  induction a with
  | nil => rfl
  | cons w a ih => simp only [List.cons_append, gives, ih]

theorem gives_skip {log : Log} (h : ∀ w ∈ log, w.cell ≠ c) (v : Val) : gives c log v = v := by
  induction log with
  | nil => rfl
  | cons w log ih =>
    simp only [gives, h w (by simp), ite_false]
    exact ih fun w hw => h w (by simp [hw])

/-- Leaving out writes to other cells changes nothing. -/
theorem gives_filter {keep : Write → Bool} {log : Log} (h : ∀ w ∈ log, w.cell = c → keep w = true) (v : Val) :
    gives c (log.filter keep) v = gives c log v := by
  induction log with
  | nil => rfl
  | cons w log ih =>
    have ih := ih fun w hw => h w (by simp [hw])
    by_cases hc : w.cell = c
    · simp [h w (by simp) hc, gives, hc, ih]
    · cases hk : keep w <;> simp [hk, gives, hc, ih]

theorem gives_map {f : Write → Write} (hf : ∀ w, (f w).cell = w.cell ∧ (f w).what = w.what) (log : Log) (v : Val) :
    gives c (log.map f) v = gives c log v := by
  induction log with
  | nil => rfl
  | cons w log ih => simp only [List.map_cons, gives, hf, ih]

/-- One of them sets the cell, so it doesn't matter what was there. -/
def Sets (c : Cell) (log : Log) : Prop := ∃ w ∈ log, w.cell = c ∧ w.what.more = none

theorem Sets.gives {log : Log} (h : Sets c log) (u v : Val) : gives c log u = gives c log v := by
  induction log with
  | nil => obtain ⟨_, hw, _⟩ := h; simp at hw
  | cons w log ih =>
    obtain ⟨x, hx, hc, hm⟩ := h
    rcases List.mem_cons.mp hx with rfl | hx
    · simp only [Live.gives, hc, ite_true]; exact more_none hm _ _
    · simp only [Live.gives, ih ⟨x, hx, hc, hm⟩]

/-! ## What is final -/

theorem firm_front {front : Log} (h : ∀ w ∈ front, w.cell = c → w.owner = none) {log : Log}
    (hs : Sets c front ∨ firm c log = true) : firm c (front ++ log) = true := by
  induction front with
  | nil =>
    rcases hs with ⟨_, hw, _⟩ | hs
    · simp at hw
    · exact hs
  | cons w front ih =>
    have ih := ih fun w hw => h w (by simp [hw])
    simp only [List.cons_append, firm]
    split
    · next hc =>
      simp only [h w (by simp) hc, Option.isNone_none, Bool.true_and, Bool.or_eq_true]
      rcases hs with ⟨x, hx, hxc, hm⟩ | hs
      · rcases List.mem_cons.mp hx with rfl | hx
        · exact .inl (by simp [hm])
        · exact .inr (ih (.inl ⟨x, hx, hxc, hm⟩))
      · exact .inr (ih (.inr hs))
    · next hc =>
      rcases hs with ⟨x, hx, hxc, hm⟩ | hs
      · rcases List.mem_cons.mp hx with rfl | hx
        · exact absurd hxc hc
        · exact ih (.inl ⟨x, hx, hxc, hm⟩)
      · exact ih (.inr hs)

theorem firm_owned {front : Log} (hs : ∃ w ∈ front, w.cell = c) (h : ∀ w ∈ front, w.cell = c → w.owner = some o) (log : Log) :
    firm c (front ++ log) = false := by
  induction front with
  | nil => obtain ⟨_, hw, _⟩ := hs; simp at hw
  | cons w front ih =>
    simp only [List.cons_append, firm]
    split
    · next hc => simp [h w (by simp) hc]
    · next hc =>
      obtain ⟨x, hx, hxc⟩ := hs
      rcases List.mem_cons.mp hx with rfl | hx
      · exact absurd hxc hc
      · exact ih ⟨x, hx, hxc⟩ fun w hw => h w (by simp [hw])

/-- Final additions leave it to the ones below. -/
theorem firm_adds {front : Log} (h : ∀ w ∈ front, w.cell = c → w.owner = none ∧ w.what.more ≠ none) (log : Log) :
    firm c (front ++ log) = firm c log := by
  induction front with
  | nil => rfl
  | cons w front ih =>
    have ih := ih fun w hw => h w (by simp [hw])
    simp only [List.cons_append, firm, ih]
    split
    · next hc =>
      have := h w (by simp) hc
      cases hm : w.what.more <;> simp_all
    · rfl

theorem firm_filter {keep : Write → Bool} {log : Log} (h : ∀ w ∈ log, w.cell = c → keep w = true) :
    firm c (log.filter keep) = firm c log := by
  induction log with
  | nil => rfl
  | cons w log ih =>
    have ih := ih fun w hw => h w (by simp [hw])
    by_cases hc : w.cell = c
    · simp [h w (by simp) hc, firm, hc, ih]
    · cases hk : keep w <;> simp [hk, firm, hc, ih]

/-- Taking something back changes nothing where all is final. -/
theorem firm_stays (taken : Nat → Nat → Bool) {log : Log} (h : firm c log = true) (v : Val) :
    gives c (log.filter (·.stays taken)) v = gives c log v ∧ firm c (log.filter (·.stays taken)) = true := by
  induction log with
  | nil => exact ⟨rfl, rfl⟩
  | cons w log ih =>
    simp only [firm] at h
    split at h
    · next hc =>
      simp only [Bool.and_eq_true, Option.isNone_iff_eq_none, Bool.or_eq_true] at h
      have hk : w.stays taken = true := by simp [Write.stays, h.1]
      simp only [List.filter_cons, hk, ite_true, gives, hc, firm, h.1, Option.isNone_none, Bool.true_and]
      rcases h.2 with hm | hf
      · exact ⟨more_none hm _ _, by simp [hm]⟩
      · exact ⟨by rw [(ih hf).1], by simp [(ih hf).2]⟩
    · next hc =>
      cases hk : w.stays taken <;> simp [hk, gives, firm, hc, ih h]

theorem firm_map {f : Write → Write} (hf : ∀ w, (f w).cell = w.cell ∧ (f w).what = w.what ∧ (w.owner = none → (f w).owner = none))
    {log : Log} (h : firm c log = true) : firm c (log.map f) = true := by
  induction log with
  | nil => rfl
  | cons w log ih =>
    simp only [firm, List.map_cons, hf] at h ⊢
    split
    · next hc =>
      simp only [hc, ite_true, Bool.and_eq_true, Option.isNone_iff_eq_none, Bool.or_eq_true] at h ⊢
      exact ⟨(hf w).2.2 h.1, h.2.imp_right ih⟩
    · next hc =>
      rw [ite_eq_right hc] at h
      exact ih h

/-! ## The notes belong to the log -/

/-- What a note says of the writes that it stands for -/
def Stands (c : Cell) (mine : Log) : Option Int → Prop
  | none => Sets c mine
  | some d => (∀ w ∈ mine, w.cell = c → w.what.more ≠ none) ∧ ∀ v, gives c mine v = v.plus d

/-- Who can take it back -/
def Note.owner (n : Note) : Option (Nat × Nat) := if n.final then none else some (n.task, n.part)

/-- The note stands for `mine`, and `older` is what was before that. -/
structure Mine (c : Cell) (n : Note) (mine older : Log) : Prop where
  some : ∃ w ∈ mine, w.cell = c
  owner : ∀ w ∈ mine, w.cell = c → w.owner = n.owner
  stands : Stands c mine n.more
  old : n.old = last c older
  adds : n.final = true → n.more ≠ none

/-- For one cell. Each note stands for the writes of one part of a task, one right after the other, and remembers what
the writes before them left. Below the oldest note, everything is final. -/
def Fits (c : Cell) : List Note → Log → Prop
  | [], log => firm c log = true
  | n :: rest, log =>
    if n.cell = c then ∃ mine older, log = mine ++ older ∧ Mine c n mine older ∧ Fits c rest older
    else Fits c rest log

theorem fits_here (h : n.cell = c) :
    Fits c (n :: rest) log ↔ ∃ mine older, log = mine ++ older ∧ Mine c n mine older ∧ Fits c rest older := by
  rw [Fits, ite_eq_left h]

theorem fits_there (h : n.cell ≠ c) : Fits c (n :: rest) log ↔ Fits c rest log := by rw [Fits, ite_eq_right h]

theorem Fits.skip {front : Log} (h : ∀ w ∈ front, w.cell ≠ c) {notes : List Note} {log : Log} (hf : Fits c notes log) :
    Fits c notes (front ++ log) := by
  induction notes with
  | nil => exact (firm_adds (fun w hw hc => absurd hc (h w hw)) log).trans hf
  | cons n rest ih =>
    by_cases hc : n.cell = c
    · rw [fits_here hc] at hf ⊢
      obtain ⟨mine, older, rfl, hm, hrest⟩ := hf
      obtain ⟨w, hw, hwc⟩ := hm.some
      refine ⟨front ++ mine, older, by simp, ⟨⟨w, by simp [hw], hwc⟩, ?_, ?_, hm.old, hm.adds⟩, hrest⟩
      · intro w hw hwc
        rcases List.mem_append.mp hw with hw | hw
        · exact absurd hwc (h w hw)
        · exact hm.owner w hw hwc
      · have := hm.stands
        cases hmore : n.more with
        | none =>
          rw [hmore] at this
          obtain ⟨x, hx, hs⟩ := this
          exact ⟨x, by simp [hx], hs⟩
        | some d =>
          rw [hmore] at this
          refine ⟨fun w hw hwc => ?_, fun v => by rw [gives_append, gives_skip h, this.2]⟩
          rcases List.mem_append.mp hw with hw | hw
          · exact absurd hwc (h w hw)
          · exact this.1 w hw hwc
    · rw [fits_there hc] at hf ⊢
      exact ih hf

theorem fits_none {notes : List Note} (h : ∀ n ∈ notes, n.cell ≠ c) {log : Log} : Fits c notes log ↔ firm c log = true := by
  induction notes with
  | nil => rfl
  | cons n rest ih =>
    rw [fits_there (h n (by simp))]
    exact ih fun n hn => h n (by simp [hn])

/-- The same writes, or the same with other owners -/
theorem Stands.of {mine mine' : Log} (hs : ∀ m : Option Int, m = none → Sets c mine → Sets c mine')
    (ha : (∀ w ∈ mine, w.cell = c → w.what.more ≠ none) → ∀ w ∈ mine', w.cell = c → w.what.more ≠ none)
    (hg : ∀ v, gives c mine' v = gives c mine v) {m : Option Int} (h : Stands c mine m) : Stands c mine' m := by
  cases m with
  | none => exact hs none rfl h
  | some d => exact ⟨ha h.1, fun v => by rw [hg, h.2]⟩

theorem Stands.filter {keep : Write → Bool} {mine : Log} (hk : ∀ w ∈ mine, w.cell = c → keep w = true) {m : Option Int}
    (h : Stands c mine m) : Stands c (mine.filter keep) m :=
  h.of (fun _ _ ⟨w, hw, hc, hm⟩ => ⟨w, List.mem_filter.mpr ⟨hw, hk w hw hc⟩, hc, hm⟩)
    (fun ha w hw => ha w (List.mem_filter.mp hw).1) (gives_filter hk)

theorem Stands.map {f : Write → Write} (hf : ∀ w, (f w).cell = w.cell ∧ (f w).what = w.what) {mine : Log} {m : Option Int}
    (h : Stands c mine m) : Stands c (mine.map f) m := by
  refine h.of (fun _ _ ⟨w, hw, hc, hm⟩ => ⟨f w, List.mem_map_of_mem hw, by rw [(hf w).1, hc], by rw [(hf w).2, hm]⟩) ?_ (gives_map hf mine)
  intro ha w hw hc
  obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hw
  rw [(hf x).2]
  exact ha x hx ((hf x).1 ▸ hc)

/-! ## Taking back -/

def picks (taken : Nat → Nat → Bool) (n : Note) : Bool := !n.final && taken n.task n.part

theorem under_not {taken : Note → Bool} {notes : List Note} (h : ∀ n ∈ notes, taken n → n.cell ≠ c) :
    under taken c v notes = v := by
  induction notes with
  | nil => rfl
  | cons n rest ih =>
    have ih := ih fun n hn => h n (by simp [hn])
    unfold under
    split
    · next hc =>
      split
      · next ht => exact absurd hc (h n (by simp) ht)
      · split
        · rfl
        · rw [ite_eq_right]
          simp only [List.any_eq_true, Bool.and_eq_true, decide_eq_true_eq, not_exists, not_and]
          exact fun x hx ht => h x (by simp [hx]) ht
    · exact ih

theorem Mine.gone {taken : Nat → Nat → Bool} (h : Mine c n mine older) (ht : picks taken n = true) :
    ∀ w ∈ mine.filter (·.stays taken), w.cell ≠ c := by
  intro w hw hc
  have hw := List.mem_filter.mp hw
  simp only [picks, Bool.and_eq_true, Bool.not_eq_true'] at ht
  have := hw.2
  simp [Write.stays, h.owner w hw.1 hc, Note.owner, ht.1, ht.2] at this

theorem Mine.stays {taken : Nat → Nat → Bool} (h : Mine c n mine older) (ht : ¬picks taken n = true) :
    ∀ w ∈ mine, w.cell = c → w.stays taken = true := by
  intro w hw hc
  cases hf : n.final <;> simp_all [Write.stays, h.owner w hw hc, Note.owner, picks]

theorem under_fits (taken : Nat → Nat → Bool) {notes : List Note} {log : Log} (h : Fits c notes log) :
    under (picks taken) c (last c log) notes = last c (log.filter (·.stays taken)) := by
  induction notes generalizing log with
  | nil => exact (firm_stays taken h _).1.symm
  | cons n rest ih =>
    unfold under
    split
    · next hc =>
      obtain ⟨mine, older, rfl, hm, hrest⟩ := (fits_here hc).mp h
      have hi := ih hrest
      split
      · next ht => rw [hm.old, hi, List.filter_append, last, last, gives_append, gives_skip (hm.gone ht)]
      · next ht =>
        rw [List.filter_append]
        simp only [last] at hi ⊢
        rw [gives_append, gives_append, gives_filter (hm.stays ht)]
        have hs := hm.stands
        split
        · next hmore => rw [hmore] at hs; exact hs.gives _ _
        · next d hmore =>
          rw [hmore] at hs
          rw [hs.2, hs.2, hm.old, ← hi]
          split
          · rfl
          · next hn =>
            rw [under_not]
            intro x hx ht hxc
            exact hn (List.any_eq_true.mpr ⟨x, hx, by simp [ht, hxc]⟩)
    · next hc => exact ih ((fits_there hc).mp h)

theorem relink_fits (taken : Nat → Nat → Bool) {notes : List Note} {log : Log} (h : Fits c notes log) :
    Fits c (relink (picks taken) notes) (log.filter (·.stays taken)) := by
  induction notes generalizing log with
  | nil => exact (firm_stays taken h (.num 0)).2
  | cons n rest ih =>
    unfold relink
    by_cases hc : n.cell = c
    · obtain ⟨mine, older, rfl, hm, hrest⟩ := (fits_here hc).mp h
      rw [List.filter_append]
      split
      · next ht => exact Fits.skip (hm.gone ht) (ih hrest)
      · next ht =>
        obtain ⟨x, hx, hxc⟩ := hm.some
        refine (fits_here (by exact hc)).mpr ⟨_, _, rfl, ⟨⟨x, List.mem_filter.mpr ⟨hx, hm.stays ht x hx hxc⟩, hxc⟩,
          fun w hw => hm.owner w (List.mem_filter.mp hw).1, hm.stands.filter (hm.stays ht), ?_, hm.adds⟩, ih hrest⟩
        show under _ n.cell n.old rest = _
        rw [hc, hm.old]
        exact under_fits taken hrest
    · have h := (fits_there hc).mp h
      split
      · exact ih h
      · exact (fits_there (by exact hc)).mpr (ih h)

/-! ## Additions that are final -/

/-- One is only there above an older note for its cell. -/
def Sifted : List Note → Prop
  | [] => True
  | n :: rest => (n.final = true → rest.any (·.cell = n.cell) = true) ∧ Sifted rest

theorem sift_cons (n : Note) (rest : List Note) :
    sift (n :: rest) = if n.final && !(sift rest).any (·.cell = n.cell) then sift rest else n :: sift rest := rfl

theorem sift_sifted (notes : List Note) : Sifted (sift notes) := by
  induction notes with
  | nil => trivial
  | cons n rest ih =>
    rw [sift_cons]
    split
    · exact ih
    · next h => exact ⟨fun hf => by simpa [hf] using h, ih⟩

theorem sift_mem {notes : List Note} (h : n ∈ sift notes) : n ∈ notes := by
  induction notes with
  | nil => simp [sift] at h
  | cons x rest ih =>
    rw [sift_cons] at h
    split at h
    · exact List.mem_cons_of_mem _ (ih h)
    · rcases List.mem_cons.mp h with rfl | h
      · exact List.mem_cons_self
      · exact List.mem_cons_of_mem _ (ih h)

theorem sift_fits {notes : List Note} {log : Log} (h : Fits c notes log) : Fits c (sift notes) log := by
  induction notes generalizing log with
  | nil => exact h
  | cons n rest ih =>
    rw [sift_cons]
    by_cases hc : n.cell = c
    · obtain ⟨mine, older, rfl, hm, hrest⟩ := (fits_here hc).mp h
      split
      · next hs =>
        simp only [Bool.and_eq_true, Bool.not_eq_true'] at hs
        have none : ∀ x ∈ sift rest, x.cell ≠ c := fun x hx hxc => by
          have := List.any_eq_false.mp hs.2 x hx
          simp [hxc, hc] at this
        refine (fits_none none).mpr (firm_front (fun w hw hwc => ?_) (.inr ((fits_none none).mp (ih hrest))))
        rw [hm.owner w hw hwc, Note.owner, hs.1, ite_eq_left rfl]
      · exact (fits_here hc).mpr ⟨_, _, rfl, hm, ih hrest⟩
    · have h := ih ((fits_there hc).mp h)
      split
      · exact h
      · exact (fits_there hc).mpr h

theorem Sifted.map {f : Note → Note} (hc : ∀ x y : Note, x.cell = y.cell → (f x).cell = (f y).cell) (hf : ∀ x, (f x).final = x.final)
    {notes : List Note} (h : Sifted notes) : Sifted (notes.map f) := by
  induction notes with
  | nil => trivial
  | cons n rest ih =>
    refine ⟨fun hn => ?_, ih h.2⟩
    obtain ⟨x, hx, hxc⟩ := List.any_eq_true.mp (h.1 (hf n ▸ hn))
    exact List.any_eq_true.mpr ⟨f x, List.mem_map_of_mem hx, by simpa using hc x n (by simpa using hxc)⟩

theorem Sifted.keep {keep : Cell → Bool} {notes : List Note} (h : Sifted notes) : Sifted (notes.filter (keep ·.cell)) := by
  induction notes with
  | nil => trivial
  | cons n rest ih =>
    rw [List.filter_cons]
    split
    · next hk =>
      refine ⟨fun hn => ?_, ih h.2⟩
      obtain ⟨x, hx, hxc⟩ := List.any_eq_true.mp (h.1 hn)
      exact List.any_eq_true.mpr ⟨x, List.mem_filter.mpr ⟨hx, by rwa [of_decide_eq_true hxc]⟩, hxc⟩
    · exact ih h.2

/-! ## Cells -/

theorem look_filter {keep : Cell → Bool} {cells : Cells} :
    look c (cells.filter (keep ·.1)) = if keep c then look c cells else .num 0 := by
  induction cells with
  | nil => simp [look]
  | cons x rest ih =>
    obtain ⟨d, v⟩ := x
    by_cases hd : d = c
    · subst hd
      cases hk : keep d <;> simp [hk, look, ih]
    · cases hk : keep d <;> simp [hk, look, hd, ih]

theorem look_put (c d : Cell) (v : Val) (cells : Cells) : look c (put d v cells) = if d = c then v else look c cells := by
  unfold put
  simp only [look]
  split
  · rfl
  · next h =>
    have := look_filter (c := c) (keep := fun x => decide (x ≠ d)) (cells := cells)
    rw [this]
    simp [Ne.symm h]

theorem look_puts (f : Cell → Val) (notes : List Note) (cells : Cells) :
    look c (notes.foldl (fun cells n => put n.cell (f n.cell) cells) cells)
      = if notes.any (·.cell = c) then f c else look c cells := by
  induction notes generalizing cells with
  | nil => simp
  | cons n rest ih =>
    rw [List.foldl_cons, ih, look_put]
    by_cases hr : rest.any (·.cell = c)
    · simp [hr]
    · by_cases hn : n.cell = c
      · simp [hn]
      · simp [hr, hn]

theorem look_back (m : Mem) (taken : Note → Bool) (c : Cell) :
    look c (m.back taken).cells = under taken c (look c m.cells) m.notes := by
  have := look_puts (c := c) (fun c => under taken c (look c m.cells) m.notes) (m.notes.filter taken) m.cells
  unfold Mem.back
  simp only at this ⊢
  rw [this]
  split
  · rfl
  · next h =>
    rw [under_not]
    intro n hn ht hc
    apply h
    simp only [List.any_eq_true, decide_eq_true_eq]
    exact ⟨n, List.mem_filter.mpr ⟨hn, ht⟩, hc⟩

/-! ## The law -/

/-- Memory is what the log says. -/
structure Law (m : Mem) (log : Log) : Prop where
  cells : ∀ c, look c m.cells = last c log
  notes : ∀ c, Fits c m.notes log
  sifted : Sifted m.notes

theorem again_mem {w : What} {notes : List Note} (h : n ∈ again c w notes) :
    ∃ x ∈ notes, x.task = n.task ∧ x.cell = n.cell ∧ x.old = n.old := by
  induction notes with
  | nil => simp [again] at h
  | cons x rest ih =>
    unfold again at h
    split at h
    · rcases List.mem_cons.mp h with rfl | h
      · exact ⟨x, by simp, rfl, rfl, rfl⟩
      · exact ⟨n, by simp [h], rfl, rfl, rfl⟩
    · rcases List.mem_cons.mp h with rfl | h
      · exact ⟨n, by simp, rfl, rfl, rfl⟩
      · obtain ⟨y, hy, h⟩ := ih h
        exact ⟨y, by simp [hy], h⟩

theorem again_any (w : What) (notes : List Note) (d : Cell) : (again c w notes).any (·.cell = d) = notes.any (·.cell = d) := by
  induction notes with
  | nil => rfl
  | cons n rest ih => unfold again; split <;> simp [ih]

theorem again_sifted {w : What} {notes : List Note} (h : Sifted notes) : Sifted (again c w notes) := by
  induction notes with
  | nil => trivial
  | cons n rest ih =>
    unfold again
    split
    · exact h
    · exact ⟨fun hf => by rw [again_any]; exact h.1 hf, ih h.2⟩

theorem again_other (hd : d ≠ c) {w : What} {notes : List Note} {log : Log} (h : Fits d notes log) : Fits d (again c w notes) log := by
  induction notes generalizing log with
  | nil => exact h
  | cons n rest ih =>
    unfold again
    split
    · next hc =>
      have hn : n.cell ≠ d := fun he => hd (he ▸ hc)
      exact (fits_there (by exact hn)).mpr ((fits_there hn).mp h)
    · by_cases hn : n.cell = d
      · obtain ⟨mine, older, rfl, hm, hrest⟩ := (fits_here hn).mp h
        exact (fits_here hn).mpr ⟨_, _, rfl, hm, ih hrest⟩
      · exact (fits_there hn).mpr (ih ((fits_there hn).mp h))

theorem Stands.write {mine : Log} {m : Option Int} (h : Stands c mine m) (o : Option (Nat × Nat)) (w : What) (e : Option Nat) :
    Stands c (⟨o, c, w, e⟩ :: mine) (both m w.more) := by
  cases m with
  | none =>
    obtain ⟨x, hx, hs⟩ := h
    exact ⟨x, by simp [hx], hs⟩
  | some a =>
    cases w with
    | set v => exact ⟨_, List.mem_cons_self, rfl, rfl⟩
    | add b =>
      refine ⟨fun x hx hc => ?_, fun v => ?_⟩
      · rcases List.mem_cons.mp hx with rfl | hx
        · simp [What.more]
        · exact h.1 x hx hc
      · simp only [gives, ite_true, h.2, What.on, plus_plus]

theorem fits_again {w : What} {notes : List Note} {log : Log} (h : Fits c notes log) (hn : notes.find? (·.cell = c) = some n)
    (ho : n.owner = some o) : Fits c (again c w notes) (⟨some o, c, w, event⟩ :: log) := by
  induction notes with
  | nil => simp at hn
  | cons x rest ih =>
    unfold again
    by_cases hc : x.cell = c
    · simp only [List.find?_cons, hc, decide_true] at hn
      cases hn
      obtain ⟨mine, older, rfl, hm, hrest⟩ := (fits_here hc).mp h
      rw [ite_eq_left hc]
      refine (fits_here (by exact hc)).mpr ⟨⟨some o, c, w, event⟩ :: mine, older, rfl,
        ⟨⟨_, List.mem_cons_self, rfl⟩, ?_, hm.stands.write _ w _, hm.old, ?_⟩, hrest⟩
      · intro w hw hwc
        rcases List.mem_cons.mp hw with rfl | hw
        · exact ho.symm
        · exact hm.owner w hw hwc
      · intro hf
        have hf : n.final = true := hf
        simp [Note.owner, hf] at ho
    · rw [ite_eq_right hc]
      exact (fits_there hc).mpr (ih ((fits_there hc).mp h) (by simpa [hc] using hn))

theorem Law.write {m : Mem} {w : What} (h : Law m log) :
    Law (m.write task part c w) (⟨some (task, part), c, w, event⟩ :: log) := by
  have other {d : Cell} (hd : d ≠ c) {notes : List Note} (hf : Fits d notes log) :
      Fits d notes (⟨some (task, part), c, w, event⟩ :: log) :=
    Fits.skip (front := [⟨some (task, part), c, w, event⟩]) (by simpa using Ne.symm hd) hf
  constructor
  · intro d
    simp only [Mem.write, look_put, last, gives]
    split
    · next hc => rw [hc, h.cells]; rfl
    · exact h.cells d
  · intro d
    simp only [Mem.write]
    split
    · next hn =>
      cases hf : m.notes.find? (·.cell = c) with
      | none => simp [hf] at hn
      | some n =>
      simp only [hf, Option.any_some, Note.isOf, Bool.and_eq_true, decide_eq_true_eq, Bool.not_eq_true'] at hn
      by_cases hd : d = c
      · subst hd
        exact fits_again (h.notes d) hf (by rw [Note.owner, hn.1.1, hn.1.2, hn.2]; rfl)
      · exact other hd (again_other hd (h.notes d))
    · by_cases hd : c = d
      · subst hd
        refine (fits_here rfl).mpr ⟨[_], log, rfl, ⟨⟨_, List.mem_cons_self, rfl⟩, by simp [Note.owner], ?_, h.cells _, by simp⟩, h.notes _⟩
        cases w with
        | set v => exact ⟨_, List.mem_cons_self, rfl, rfl⟩
        | add d => exact ⟨by simp [What.more], fun v => by simp [gives, What.on]⟩
      · exact (fits_there (by exact hd)).mpr (other (Ne.symm hd) (h.notes d))
  · simp only [Mem.write]
    split
    · exact again_sifted h.sifted
    · exact ⟨by simp, h.sifted⟩

theorem Law.back {m : Mem} (h : Law m log) (taken : Nat → Nat → Bool) :
    Law (m.back (picks taken)) (log.filter (·.stays taken)) :=
  ⟨fun c => by rw [look_back, h.cells, under_fits taken (h.notes c)], fun c => sift_fits (relink_fits taken (h.notes c)), sift_sifted _⟩

theorem settle_mem {task : Nat} {over : List Cell} {notes : List Note} (h : n ∈ Live.settle task over notes) :
    ∃ x ∈ notes, x.task = n.task ∧ x.cell = n.cell ∧ x.old = n.old := by
  induction notes generalizing over with
  | nil => simp [Live.settle] at h
  | cons x rest ih =>
    have later {over : List Cell} (h : n ∈ Live.settle task over rest) : ∃ y ∈ x :: rest, y.task = n.task ∧ y.cell = n.cell ∧ y.old = n.old := by
      obtain ⟨y, hy, h⟩ := ih h
      exact ⟨y, by simp [hy], h⟩
    unfold Live.settle at h
    (repeat' split at h) <;> first
      | exact later h
      | rcases List.mem_cons.mp h with rfl | h
        · exact ⟨_, List.mem_cons_self, rfl, rfl, rfl⟩
        · exact later h

theorem settle_gone {over : List Cell} (hc : c ∈ over) (notes : List Note) :
    ∀ n ∈ Live.settle task over notes, n.cell ≠ c := by
  induction notes generalizing over with
  | nil => simp [Live.settle]
  | cons n rest ih =>
    unfold Live.settle
    split
    · exact ih hc
    · next hn =>
      split
      · split
        · exact ih (by simp [hc])
        · intro x hx
          rcases List.mem_cons.mp hx with rfl | hx
          · exact fun h => hn (h ▸ hc)
          · exact ih hc x hx
      · intro x hx
        rcases List.mem_cons.mp hx with rfl | hx
        · exact fun h => hn (h ▸ hc)
        · exact ih hc x hx

theorem Write.settle_same (w : Write) : (w.settle task).cell = w.cell ∧ (w.settle task).what = w.what := by
  unfold Write.settle; split <;> exact ⟨rfl, rfl⟩

theorem last_settle (log : Log) : last c (log.map (·.settle task)) = last c log := gives_map Write.settle_same log _

theorem Mine.settle (h : Mine c n mine older) {n' : Note} (ho : ∀ w : Write, w.owner = n.owner → (w.settle task).owner = n'.owner)
    (hm : n'.more = n.more) (hold : n'.old = n.old) (ha : n'.final = true → n'.more ≠ none) :
    Mine c n' (mine.map (·.settle task)) (older.map (·.settle task)) := by
  obtain ⟨x, hx, hxc⟩ := h.some
  refine ⟨⟨_, List.mem_map_of_mem hx, by rw [(x.settle_same).1, hxc]⟩, ?_, hm ▸ h.stands.map Write.settle_same,
    by rw [last_settle, hold, h.old], ha⟩
  intro w hw hwc
  obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hw
  exact ho y (h.owner y hy ((y.settle_same).1 ▸ hwc))

theorem settle_fits {over : List Cell} (hc : c ∉ over) {notes : List Note} {log : Log} (h : Fits c notes log) :
    Fits c (Live.settle task over notes) (log.map (·.settle task)) := by
  induction notes generalizing over log with
  | nil => exact firm_map (fun w => ⟨(w.settle_same).1, (w.settle_same).2, fun ho => by simp [Write.settle, ho]⟩) h
  | cons n rest ih =>
    unfold Live.settle
    by_cases hn : n.cell = c
    · obtain ⟨mine, older, rfl, hm, hrest⟩ := (fits_here hn).mp h
      rw [ite_eq_right (hn ▸ hc), List.map_append]
      split
      · next ht =>
        have final (w : Write) (ho : w.owner = n.owner) : (w.settle task).owner = none := by
          unfold Note.owner at ho
          cases hf : n.final <;> simp [Write.settle, ho, hf, ht]
        split
        · next hmore =>
          rw [hn, fits_none (settle_gone (by simp) rest)]
          have hs := hm.stands
          rw [Option.isNone_iff_eq_none.mp hmore] at hs
          obtain ⟨x, hx, hxc, hxm⟩ := hs
          refine firm_front ?_ (.inl ⟨_, List.mem_map_of_mem hx, by rw [(x.settle_same).1, hxc], by rw [(x.settle_same).2, hxm]⟩)
          intro w hw hwc
          obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hw
          exact final y (hm.owner y hy ((y.settle_same).1 ▸ hwc))
        · next hmore =>
          exact (fits_here (by exact hn)).mpr ⟨_, _, rfl,
            hm.settle (n' := { n with final := true }) (fun w ho => final w ho) rfl rfl (fun _ he => hmore (by simp_all)), ih hc hrest⟩
      · next ht =>
        refine (fits_here hn).mpr ⟨_, _, rfl, hm.settle (fun w ho => ?_) rfl rfl hm.adds, ih hc hrest⟩
        rw [← ho]
        unfold Note.owner at ho
        cases hf : n.final <;> simp [Write.settle, ho, hf, ht]
    · have h := (fits_there hn).mp h
      (repeat' split) <;> first
        | exact ih hc h
        | exact ih (by simp [hc, Ne.symm hn]) h
        | exact (fits_there (by exact hn)).mpr (ih hc h)

theorem Law.settle {m : Mem} (h : Law m log) (task : Nat) :
    Law { m with notes := sift (Live.settle task [] m.notes) } (log.map (·.settle task)) :=
  ⟨fun c => by rw [last_settle]; exact h.cells c, fun c => sift_fits (settle_fits (by simp) (h.notes c)), sift_sifted _⟩

variable {task to part : Nat}

theorem Write.give_same (w : Write) : (w.give task to part).cell = w.cell ∧ (w.give task to part).what = w.what := by
  unfold Write.give; (repeat' split) <;> exact ⟨rfl, rfl⟩
theorem Note.give_cell (n : Note) : (n.give task to part).cell = n.cell := by unfold Note.give; split <;> rfl
theorem Note.give_old (n : Note) : (n.give task to part).old = n.old := by unfold Note.give; split <;> rfl
theorem Note.give_more (n : Note) : (n.give task to part).more = n.more := by unfold Note.give; split <;> rfl
theorem Note.give_final (n : Note) : (n.give task to part).final = n.final := by unfold Note.give; split <;> rfl

theorem last_give (log : Log) : last c (log.map (·.give task to part)) = last c log := gives_map Write.give_same log _

/-- Notes and writes get their new owner together, so they still belong to each other. -/
theorem give_fits {notes : List Note} {log : Log} (h : Fits c notes log) :
    Fits c (notes.map (·.give task to part)) (log.map (·.give task to part)) := by
  induction notes generalizing log with
  | nil => exact firm_map (fun w => ⟨(w.give_same).1, (w.give_same).2, fun ho => by simp [Write.give, ho]⟩) h
  | cons n rest ih =>
    rw [List.map_cons]
    by_cases hn : n.cell = c
    · obtain ⟨mine, older, rfl, hm, hrest⟩ := (fits_here hn).mp h
      obtain ⟨x, hx, hxc⟩ := hm.some
      refine (fits_here (by rw [Note.give_cell, hn])).mpr ⟨_, _, List.map_append,
        ⟨⟨_, List.mem_map_of_mem hx, by rw [(x.give_same).1, hxc]⟩, ?_, ?_, ?_, ?_⟩, ih hrest⟩
      · intro w hw hwc
        obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hw
        have ho := hm.owner y hy ((y.give_same).1 ▸ hwc)
        cases hf : n.final with
        | true => simp [Write.give, ho, Note.owner, Note.give, hf]
        | false =>
          by_cases ht : n.task = task <;> simp [Write.give, ho, Note.owner, Note.give, hf, ht]
      · rw [Note.give_more]; exact hm.stands.map Write.give_same
      · rw [last_give, Note.give_old, hm.old]
      · rw [Note.give_final, Note.give_more]; exact hm.adds
    · exact (fits_there (by rwa [Note.give_cell])).mpr (ih ((fits_there hn).mp h))

theorem Law.give {m : Mem} (h : Law m log) : Law (m.act (.give task to part)) (log.map (·.give task to part)) :=
  ⟨fun c => by rw [last_give]; exact h.cells c, fun c => give_fits (h.notes c),
    h.sifted.map (fun x y he => by rw [Note.give_cell, Note.give_cell, he]) Note.give_final⟩

theorem keep_fits {keep : Cell → Bool} (hc : keep c) {notes : List Note} {log : Log} (h : Fits c notes log) :
    Fits c (notes.filter (keep ·.cell)) (log.filter (keep ·.cell)) := by
  have kept (log : Log) : ∀ w ∈ log, w.cell = c → keep w.cell = true := fun w _ hw => by rw [hw, hc]
  induction notes generalizing log with
  | nil => exact (firm_filter (kept log)).trans h
  | cons n rest ih =>
    rw [List.filter_cons]
    by_cases hn : n.cell = c
    · obtain ⟨mine, older, rfl, hm, hrest⟩ := (fits_here hn).mp h
      rw [ite_eq_left (by rw [hn, hc]), List.filter_append]
      obtain ⟨x, hx, hxc⟩ := hm.some
      exact (fits_here hn).mpr ⟨_, _, rfl, ⟨⟨x, List.mem_filter.mpr ⟨hx, kept mine x hx hxc⟩, hxc⟩,
        fun w hw => hm.owner w (List.mem_filter.mp hw).1, hm.stands.filter (kept mine),
        hm.old.trans (gives_filter (kept older) _).symm, hm.adds⟩, ih hrest⟩
    · have h := ih ((fits_there hn).mp h)
      split
      · exact (fits_there hn).mpr h
      · exact h

theorem Law.keep {m : Mem} (h : Law m log) (keep : Cell → Bool) (rows : Nat) :
    Law ⟨m.cells.filter (keep ·.1), m.notes.filter (keep ·.cell), rows⟩ (log.filter (keep ·.cell)) := by
  have gone (c : Cell) (hc : keep c = false) : ∀ w ∈ log.filter (keep ·.cell), w.cell ≠ c := by
    intro w hw he
    have := (List.mem_filter.mp hw).2
    simp [he, hc] at this
  refine ⟨fun c => ?_, fun c => ?_, h.sifted.keep⟩
  · rw [look_filter]
    cases hc : keep c with
    | false => exact (gives_skip (gone c hc) _).symm
    | true => exact (h.cells c).trans (gives_filter (fun w _ hw => by rw [hw, hc]) _).symm
  · cases hc : keep c with
    | true => exact keep_fits hc (h.notes c)
    | false =>
      rw [fits_none]
      · have := firm_adds (c := c) (fun w hw he => absurd he (gone c hc w hw)) []
        rwa [List.append_nil] at this
      · intro n hn hnc
        have := (List.mem_filter.mp hn).2
        simp [hnc, hc] at this

/-- A note for a cell is there exactly while somebody can still change it by taking something back. -/
theorem noted_held {notes : List Note} {log : Log} (h : Fits c notes log) (hs : Sifted notes) :
    notes.any (·.cell = c) = held c log := by
  induction notes generalizing log with
  | nil => simp [held, show firm c log = true from h]
  | cons n rest ih =>
    by_cases hc : n.cell = c
    · obtain ⟨mine, older, rfl, hm, hrest⟩ := (fits_here hc).mp h
      have hi := ih hrest hs.2
      simp only [List.any_cons, hc, decide_true, Bool.true_or, held]
      cases hf : n.final with
      | false => rw [firm_owned hm.some (o := (n.task, n.part)) (fun w hw hwc => by rw [hm.owner w hw hwc, Note.owner, hf]; rfl)]; rfl
      | true =>
        have hst := hm.stands
        cases hmore : n.more with
        | none => exact absurd hmore (hm.adds hf)
        | some d =>
          rw [hmore] at hst
          rw [firm_adds fun w hw hwc => ⟨by rw [hm.owner w hw hwc, Note.owner, hf]; rfl, hst.1 w hw hwc⟩]
          have := hs.1 hf
          rw [hc, hi] at this
          exact this.symm
    · simpa [hc] using ih ((fits_there hc).mp h) hs.2

theorem Law.first {m : Mem} (h : Law m log) (scope name : Nat) (n : Int) (event : Nat) :
    Law (m.act (.first scope name n)) ((Op.first scope name n).log event log) := by
  simp only [Mem.act, Op.log, noted_held (h.notes (.slot scope name)) h.sifted]
  split
  · exact h
  · next hh =>
    refine ⟨fun d => ?_, fun d => ?_, h.sifted⟩
    · simp only [look_put, last, gives]
      split
      · rfl
      · exact h.cells d
    · by_cases hd : d = .slot scope name
      · subst hd
        rw [fits_none]
        · simp [firm, What.more]
        · intro x hx hc
          apply hh
          rw [← noted_held (h.notes (.slot scope name)) h.sifted]
          exact List.any_eq_true.mpr ⟨x, hx, by simp [hc]⟩
      · exact Fits.skip (front := [⟨none, .slot scope name, .set (.num n), none⟩]) (by simpa using Ne.symm hd) (h.notes d)

theorem act_law {m : Mem} (h : Law m log) (event : Nat) (op : Op) : Law (m.act op) (op.log event log) := by
  cases op with
  | write => exact h.write
  | make => exact ⟨h.cells, h.notes, h.sifted⟩
  | back task part =>
    have := h.back fun t p => t = task && part ≤ p
    have same : (picks fun t p => t = task && part ≤ p) = fun n => !n.final && n.task = task && part ≤ n.part := by
      funext n; simp only [picks, Bool.and_assoc]
    rw [same] at this
    exact this
  | settle task => exact h.settle task
  | give task to part => exact h.give
  | keep keep => exact h.keep (Cell.kept keep) m.rows
  | first scope name n => exact h.first scope name n event

theorem acts_law {m : Mem} (h : Law m log) (event : Nat) (ops : List Op) :
    Law (ops.foldl Mem.act m) (ops.foldl (Op.log event) log) := by
  induction ops generalizing m log with
  | nil => exact h
  | cons op ops ih => exact ih (act_law h event op)

/-! ## Cleanup keeps the law -/

theorem places_twice (i j r : Nat) : places i j (places i j r) = r := by unfold places; split <;> split <;> grind

theorem Cell.move_twice (h : ∀ r, p (p r) = r) (c : Cell) : (c.move p).move p = c := by cases c <;> simp [Cell.move, h]

theorem Val.move_twice (h : ∀ r, p (p r) = r) (v : Val) : (v.move p).move p = v := by cases v <;> simp [Val.move, h]

def Write.move (p : Nat → Nat) (w : Write) : Write := { w with cell := w.cell.move p, what := w.what.move p }

theorem move_eq (h : ∀ r, p (p r) = r) (c d : Cell) : c.move p = d ↔ c = d.move p :=
  ⟨fun e => by rw [← e, Cell.move_twice h], fun e => by rw [e, Cell.move_twice h]⟩

theorem look_move (h : ∀ r, p (p r) = r) (c : Cell) (cells : Cells) :
    look c (cells.map fun (c, v) => (c.move p, v.move p)) = (look (c.move p) cells).move p := by
  induction cells with
  | nil => rfl
  | cons x rest ih => simp only [List.map_cons, look, move_eq h, ih]; split <;> rfl

theorem Val.plus_move (p : Nat → Nat) (v : Val) (d : Int) : (v.move p).plus d = (v.plus d).move p := by cases v <;> rfl

theorem What.on_move (p : Nat → Nat) (w : What) (v : Val) : (w.move p).on (v.move p) = (w.on v).move p := by
  cases w with
  | set => rfl
  | add d => exact Val.plus_move p v d

theorem What.move_more (p : Nat → Nat) (w : What) : (w.move p).more = w.more := by cases w <;> rfl

theorem gives_move (h : ∀ r, p (p r) = r) (c : Cell) (log : Log) (v : Val) :
    gives c (log.map (·.move p)) (v.move p) = (gives (c.move p) log v).move p := by
  induction log with
  | nil => rfl
  | cons w rest ih =>
    simp only [List.map_cons, gives, Write.move, move_eq h] at *
    rw [ih]
    split
    · exact What.on_move p _ _
    · rfl

theorem last_move (h : ∀ r, p (p r) = r) (c : Cell) (log : Log) :
    last c (log.map (·.move p)) = (last (c.move p) log).move p := gives_move h c log (.num 0)

theorem firm_move (h : ∀ r, p (p r) = r) (c : Cell) (log : Log) : firm c (log.map (·.move p)) = firm (c.move p) log := by
  induction log with
  | nil => rfl
  | cons w rest ih => simp only [List.map_cons, firm, Write.move, move_eq h, What.move_more] at *; rw [ih]

theorem fits_move (h : ∀ r, p (p r) = r) {notes : List Note} {log : Log} (hf : Fits (c.move p) notes log) :
    Fits c (notes.map (·.move p)) (log.map (·.move p)) := by
  induction notes generalizing log with
  | nil => exact (firm_move h c log).trans hf
  | cons n rest ih =>
    rw [List.map_cons]
    by_cases hc : n.cell = c.move p
    · obtain ⟨mine, older, rfl, hm, hrest⟩ := (fits_here hc).mp hf
      have cell {w : Write} : (w.move p).cell = c ↔ w.cell = c.move p := move_eq h _ _
      obtain ⟨x, hx, hxc⟩ := hm.some
      refine (fits_here (n := n.move p) ((move_eq h _ _).mpr hc)).mpr
        ⟨mine.map (·.move p), older.map (·.move p), by simp, ⟨⟨x.move p, List.mem_map_of_mem hx, cell.mpr hxc⟩, ?_, ?_, ?_, hm.adds⟩, ih hrest⟩
      · intro w hw hwc
        obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hw
        exact hm.owner y hy (cell.mp hwc)
      · show Stands c _ n.more
        have hs := hm.stands
        cases hmore : n.more with
        | none =>
          rw [hmore] at hs
          obtain ⟨y, hy, hyc, hym⟩ := hs
          exact ⟨y.move p, List.mem_map_of_mem hy, cell.mpr hyc, (What.move_more p _).trans hym⟩
        | some d =>
          rw [hmore] at hs
          refine ⟨fun w hw hwc => ?_, fun v => ?_⟩
          · obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hw
            exact fun he => hs.1 y hy (cell.mp hwc) ((What.move_more p _).symm.trans he)
          · have := gives_move h c mine (v.move p)
            rwa [Val.move_twice h, hs.2, ← Val.plus_move, Val.move_twice h] at this
      · rw [last_move h, ← hm.old]
        rfl
    · refine (fits_there (n := n.move p) fun hn => hc ((move_eq h _ _).mp hn)).mpr ?_
      exact ih ((fits_there hc).mp hf)

/-! ## Every order of steps -/

/-- The event that goes on in a step -/
def Control.event (k : Control) (s : Step) : Nat := ((k.acts s).map Task.root).getD 0

/-- The log after one step -/
def Engine.log (e : Engine) (log : Log) : Step → Log
  | .move i j => if i < e.mem.rows && j < e.mem.rows then log.map (·.move (places i j)) else log
  | .cut n => if e.control.below n && e.mem.canCut n then log.filter (·.cell.below n) else log
  | s => (plan e.control e.mem s).ops.foldl (Op.log (e.control.event s)) log

theorem step_law {e : Engine} (h : Law e.mem log) (s : Step) : Law (e.step s).1.mem (e.log log s) := by
  cases s with
  | move i j =>
    simp only [Engine.step, Engine.log]
    split
    · exact ⟨fun c => by
        rw [last_move (places_twice i j), ← h.cells]; exact look_move (places_twice i j) c _,
        fun c => fits_move (places_twice i j) (h.notes _),
        h.sifted.map (f := (·.move (places i j))) (fun x y he => congrArg (Cell.move _) he) fun _ => rfl⟩
    · exact h
  | cut n =>
    simp only [Engine.step, Engine.log]
    split
    · next hc =>
      simp only [Mem.canCut, Bool.and_eq_true, List.all_eq_true] at hc
      have notes : e.mem.notes.filter (·.cell.below n) = e.mem.notes := List.filter_eq_self.mpr fun x hx => by
        have := hc.2.1.2 x hx
        simp only [Note.below, Bool.and_eq_true] at this
        exact this.1
      have := h.keep (Cell.below n) n
      rwa [notes] at this
    · exact h
  | _ => exact acts_law h _ _

/-- All writes that nobody took back, newest first -/
def Engine.history (e : Engine) (log : Log) : List Step → Log
  | [] => log
  | s :: rest => (e.step s).1.history (e.log log s) rest

theorem run_law {e : Engine} (h : Law e.mem log) (steps : List Step) : Law (e.run steps).mem (e.history log steps) := by
  induction steps generalizing e log with
  | nil => exact h
  | cons s rest ih => exact ih (step_law h s)

/-- The first values of the app -/
def Module.begins (m : Module) : Log := (m.first (fun _ _ => true) 1 0).foldl (Op.log 0) []

/-- **For every order of steps:** a cell holds what the writes make that weren't taken back, as if the others had never been. Without one it
holds its first value, or zero. `Op.log` says what is taken back: after `else undo` all writes of that event, after a bug those since
the task's last pause. -/
theorem state_is_history (m : Module) (steps : List Step) (c : Cell) :
    look c ((Engine.begin m).run steps).mem.cells = last c ((Engine.begin m).history m.begins steps) :=
  (run_law (acts_law (m := {}) (log := []) ⟨fun _ => rfl, fun _ => rfl, trivial⟩ 0 _) steps).cells c

/-- So `else undo` leaves in each cell what the writes of the others make: what they added stays, and so does what they set. -/
theorem undo_leaves_others {m : Mem} (h : Law m log) (task : Nat) (c : Cell) :
    look c (m.act (.back task 0)).cells = last c (log.filter fun w => !w.owner.any (·.1 = task)) := by
  rw [(act_law h 0 _).cells]
  simp only [Op.log]
  congr 2
  funext w
  cases ho : w.owner <;> simp [Write.stays, ho]

end Drip.Live
