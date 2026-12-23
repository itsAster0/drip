import Drip.Live

/-! What a failure leaves behind.

**The state is always what the writes give that weren't taken back.** `Log` is a list of all writes that nobody took
back, and it's here for the proof only: the engine has just the notes. `state_is_history` says it for every order of
steps, cleanup included. -/

namespace Drip.Live

/-- `by` is the task and its part, until the task is over and its writes are final. -/
structure Write where
  owner : Option (Nat × Nat)
  cell : Cell
  val : Val
  /-- The event that wrote it. This never changes. None wrote the first values. -/
  event : Option Nat

/-- Newest first -/
abbrev Log := List Write

/-- The newest write to the cell, or zero -/
def last (c : Cell) : Log → Val
  | [] => .num 0
  | w :: rest => if w.cell = c then w.val else last c rest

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

/-- Some task can still take back the newest write to this cell. -/
def held (c : Cell) (log : Log) : Bool := ((log.find? (·.cell = c)).bind (·.owner)).isSome

/-- `event` is the one that goes on in this step. -/
def Op.log (event : Nat) (log : Log) : Op → Log
  | .write task part c v => ⟨some (task, part), c, v, some event⟩ :: log
  | .make => log
  | .back task part => log.filter (·.stays fun t p => t = task && part ≤ p)
  | .settle task => log.map (·.settle task)
  | .give task to part => log.map (·.give task to part)
  | .keep which => log.filter (·.cell.kept which)
  | .first scope name n => if held (.slot scope name) log then log else ⟨none, .slot scope name, .num n, none⟩ :: log

/-! ## The newest write -/

def HasCell (c : Cell) (log : Log) : Prop := ∃ w ∈ log, w.cell = c

theorem last_skip {front : Log} (h : ∀ w ∈ front, w.cell ≠ c) (log : Log) : last c (front ++ log) = last c log := by
  induction front with
  | nil => rfl
  | cons w front ih =>
    have := h w (by simp)
    simp only [List.cons_append, last, this, ite_false]
    exact ih fun w hw => h w (by simp [hw])

/-- The newest write to a cell -/
def newest (c : Cell) (log : Log) : Option Write := log.find? (·.cell = c)

theorem last_eq (c : Cell) (log : Log) : last c log = ((newest c log).map (·.val)).getD (.num 0) := by
  induction log with
  | nil => rfl
  | cons w log ih =>
    unfold newest at *
    by_cases h : w.cell = c
    · simp [last, h]
    · simp [last, h, ih]

/-- Leaving writes out changes nothing for a cell whose newest one stays. -/
theorem newest_filter {keep : Write → Bool} {log : Log} (h : ∀ w, newest c log = some w → keep w = true) :
    newest c (log.filter keep) = newest c log := by
  induction log with
  | nil => rfl
  | cons w log ih =>
    unfold newest at *
    by_cases hc : w.cell = c
    · have := h w (by simp [hc])
      simp [this, hc]
    · have ih := ih fun w' hw' => h w' (by simpa [hc] using hw')
      cases hk : keep w <;> simp [hk, hc, ih]

theorem last_filter {keep : Write → Bool} {log : Log} (h : ∀ w, newest c log = some w → keep w = true) :
    last c (log.filter keep) = last c log := by rw [last_eq, newest_filter h, ← last_eq]

theorem newest_front {front : Log} (h : HasCell c front) (log : Log) :
    ∃ w ∈ front, w.cell = c ∧ newest c (front ++ log) = some w := by
  induction front with
  | nil => obtain ⟨w, hw, _⟩ := h; simp at hw
  | cons w front ih =>
    by_cases hc : w.cell = c
    · exact ⟨w, by simp, hc, by simp [newest, hc]⟩
    · obtain ⟨x, hx, hxc⟩ := h
      have hx : x ∈ front := by
        rcases List.mem_cons.mp hx with rfl | hx
        · exact absurd hxc hc
        · exact hx
      obtain ⟨y, hy, hyc, hn⟩ := ih ⟨x, hx, hxc⟩
      exact ⟨y, by simp [hy], hyc, by simpa [newest, hc] using hn⟩

/-! ## The notes belong to the log -/

/-- For one cell. Each note stands for the writes of one part of a task, one right after the other, and remembers what
the writes before them left. Below the oldest note, the newest write is final. -/
def Fits (c : Cell) : List Note → Log → Prop
  | [], log => ∀ w, newest c log = some w → w.owner = none
  | n :: rest, log =>
    if n.cell = c then ∃ mine older, log = mine ++ older ∧ HasCell c mine ∧
      (∀ w ∈ mine, w.cell = c → w.owner = some (n.task, n.part)) ∧ n.old = last c older ∧ Fits c rest older
    else Fits c rest log

theorem fits_here (h : n.cell = c) : Fits c (n :: rest) log ↔ ∃ mine older, log = mine ++ older ∧ HasCell c mine ∧
    (∀ w ∈ mine, w.cell = c → w.owner = some (n.task, n.part)) ∧ n.old = last c older ∧ Fits c rest older := by
  rw [Fits, ite_eq_left h]

theorem fits_there (h : n.cell ≠ c) : Fits c (n :: rest) log ↔ Fits c rest log := by rw [Fits, ite_eq_right h]

theorem Fits.skip {front : Log} (h : ∀ w ∈ front, w.cell ≠ c) {notes : List Note} {log : Log} (hf : Fits c notes log) :
    Fits c notes (front ++ log) := by
  induction notes with
  | nil =>
    intro w hw
    apply hf w
    unfold newest at *
    rw [List.find?_append] at hw
    rwa [List.find?_eq_none.mpr (by simpa using h), Option.none_or] at hw
  | cons n rest ih =>
    by_cases hc : n.cell = c
    · rw [fits_here hc] at hf ⊢
      obtain ⟨mine, older, rfl, ⟨w, hw, hwc⟩, howner, hold, hrest⟩ := hf
      refine ⟨front ++ mine, older, by simp, ⟨w, by simp [hw], hwc⟩, ?_, hold, hrest⟩
      intro w hw hwc
      rcases List.mem_append.mp hw with hw | hw
      · exact absurd hwc (h w hw)
      · exact howner w hw hwc
    · rw [fits_there hc] at hf ⊢
      exact ih hf

theorem fits_none {notes : List Note} (h : ∀ n ∈ notes, n.cell ≠ c) {log : Log} :
    Fits c notes log ↔ ∀ w, newest c log = some w → w.owner = none := by
  induction notes with
  | nil => rfl
  | cons n rest ih =>
    unfold Fits
    rw [ite_eq_right (h n (by simp))]
    exact ih fun n hn => h n (by simp [hn])

/-! ## Taking back -/

def picks (taken : Nat → Nat → Bool) (n : Note) : Bool := taken n.task n.part

theorem under_fits (taken : Nat → Nat → Bool) {notes : List Note} {log : Log} (h : Fits c notes log) :
    under (picks taken) c (last c log) notes = last c (log.filter (·.stays taken)) := by
  induction notes generalizing log with
  | nil =>
    rw [last_filter]
    · rfl
    · intro w hw
      simp [Write.stays, h w hw]
  | cons n rest ih =>
    unfold Fits at h
    unfold under
    split
    · next hc =>
      rw [ite_eq_left hc] at h
      obtain ⟨mine, older, rfl, hmine, howner, hold, hrest⟩ := h
      split
      · next ht =>
        rw [hold, ih hrest, List.filter_append, last_skip]
        intro w hw hwc
        have hw := List.mem_filter.mp hw
        have := hw.2
        simp only [Write.stays, howner w hw.1 hwc] at this
        simp [picks] at ht
        simp [ht] at this
      · next ht =>
        rw [last_filter]
        intro w hw
        obtain ⟨w', hw', hwc', hn⟩ := newest_front hmine older
        rw [hn] at hw
        cases hw
        simp only [Write.stays, howner w hw' hwc']
        simpa [picks] using ht
    · next hc =>
      rw [ite_eq_right hc] at h
      exact ih h

theorem relink_fits (taken : Nat → Nat → Bool) {notes : List Note} {log : Log} (h : Fits c notes log) :
    Fits c (relink (picks taken) notes) (log.filter (·.stays taken)) := by
  induction notes generalizing log with
  | nil =>
    intro w hw
    rw [newest_filter] at hw
    · exact h w hw
    · intro w hw
      simp [Write.stays, h w hw]
  | cons n rest ih =>
    unfold Fits at h
    unfold relink
    split at h
    · next hc =>
      obtain ⟨mine, older, rfl, ⟨x, hx, hxc⟩, howner, hold, hrest⟩ := h
      rw [List.filter_append]
      split
      · next ht =>
        refine Fits.skip ?_ (ih hrest)
        intro w hw hwc
        have hw := List.mem_filter.mp hw
        have := hw.2
        simp only [Write.stays, howner w hw.1 hwc] at this
        simp [picks] at ht
        simp [ht] at this
      · next ht =>
        unfold Fits
        rw [ite_eq_left hc]
        refine ⟨_, _, rfl, ⟨x, ?_, hxc⟩, ?_, ?_, ih hrest⟩
        · refine List.mem_filter.mpr ⟨hx, ?_⟩
          simp only [Write.stays, howner x hx hxc]
          simpa [picks] using ht
        · intro w hw
          exact howner w (List.mem_filter.mp hw).1
        · show under _ n.cell n.old rest = _
          rw [hc, hold]
          exact under_fits taken hrest
    · next hc =>
      split
      · exact ih h
      · unfold Fits
        rw [ite_eq_right hc]
        exact ih h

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
      · rfl
    · exact ih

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

theorem fits_again {notes : List Note} {log : Log} (h : Fits c notes log) (hn : notes.find? (·.cell = c) = some n) :
    Fits c notes (⟨some (n.task, n.part), c, v, event⟩ :: log) := by
  induction notes with
  | nil => simp at hn
  | cons x rest ih =>
    by_cases hc : x.cell = c
    · rw [fits_here hc] at h ⊢
      simp only [List.find?_cons, hc, decide_true] at hn
      cases hn
      obtain ⟨mine, older, rfl, _, howner, hold, hrest⟩ := h
      refine ⟨⟨some (n.task, n.part), c, v, event⟩ :: mine, older, rfl, ⟨_, List.mem_cons_self, rfl⟩, ?_, hold, hrest⟩
      intro w hw hwc
      rcases List.mem_cons.mp hw with rfl | hw
      · rfl
      · exact howner w hw hwc
    · rw [fits_there hc] at h ⊢
      exact ih h (by simpa [hc] using hn)

theorem Law.write {m : Mem} (h : Law m log) : Law (m.write task part c v) (⟨some (task, part), c, v, event⟩ :: log) := by
  constructor
  · intro d
    simp only [Mem.write, look_put, last, h.cells]
  · intro d
    unfold Mem.write
    simp only
    have other : d ≠ c → Fits d m.notes (⟨some (task, part), c, v, event⟩ :: log) := fun hd =>
      Fits.skip (front := [⟨some (task, part), c, v, event⟩]) (by simpa using Ne.symm hd) (h.notes d)
    split
    · next hn =>
      cases hf : m.notes.find? (·.cell = c) with
      | none => simp [hf] at hn
      | some n =>
      simp only [hf, Option.any_some, Bool.and_eq_true, decide_eq_true_eq] at hn
      by_cases hd : d = c
      · subst hd
        have := fits_again (v := v) (event := event) (h.notes d) hf
        rwa [hn.1, hn.2] at this
      · exact other hd
    · unfold Fits
      split
      · next hd =>
        subst hd
        exact ⟨[_], log, rfl, ⟨_, List.mem_cons_self, rfl⟩, by simp, h.cells _, h.notes _⟩
      · next hd => exact other (Ne.symm hd)

theorem Law.back {m : Mem} (h : Law m log) (taken : Nat → Nat → Bool) :
    Law (m.back (picks taken)) (log.filter (·.stays taken)) :=
  ⟨fun c => by rw [look_back, h.cells, under_fits taken (h.notes c)], fun c => relink_fits taken (h.notes c)⟩

theorem newest_map {f : Write → Write} (hf : ∀ w, (f w).cell = w.cell) (log : Log) :
    newest c (log.map f) = (newest c log).map f := by
  unfold newest
  rw [List.find?_map]
  congr 2
  funext w
  simp [hf]

theorem settle_mem {task : Nat} {final : List Cell} {notes : List Note} (h : n ∈ Live.settle task final notes) : n ∈ notes := by
  induction notes generalizing final with
  | nil => simp [Live.settle] at h
  | cons x rest ih =>
    unfold Live.settle at h
    split at h
    · exact List.mem_cons_of_mem _ (ih h)
    · split at h
      · exact List.mem_cons_of_mem _ (ih h)
      · rcases List.mem_cons.mp h with rfl | h
        · exact List.mem_cons_self
        · exact List.mem_cons_of_mem _ (ih h)

theorem settle_gone {final : List Cell} (hc : c ∈ final) (notes : List Note) :
    ∀ n ∈ Live.settle task final notes, n.cell ≠ c := by
  induction notes generalizing final with
  | nil => simp [Live.settle]
  | cons n rest ih =>
    unfold Live.settle
    split
    · exact ih (by simp [hc])
    · split
      · exact ih hc
      · next hn =>
        intro x hx
        rcases List.mem_cons.mp hx with rfl | hx
        · exact fun h => hn (h ▸ hc)
        · exact ih hc x hx

theorem Write.settle_cell (w : Write) : (w.settle task).cell = w.cell := by unfold Write.settle; split <;> rfl
theorem Write.settle_val (w : Write) : (w.settle task).val = w.val := by unfold Write.settle; split <;> rfl

theorem last_settle (log : Log) : last c (log.map (·.settle task)) = last c log := by
  rw [last_eq, last_eq, newest_map Write.settle_cell]
  cases newest c log <;> simp [Write.settle_val]

theorem settle_fits {final : List Cell} (hc : c ∉ final) {notes : List Note} {log : Log} (h : Fits c notes log) :
    Fits c (Live.settle task final notes) (log.map (·.settle task)) := by
  induction notes generalizing final log with
  | nil =>
    intro w hw
    rw [newest_map Write.settle_cell] at hw
    obtain ⟨x, hx, rfl⟩ := Option.map_eq_some_iff.mp hw
    simp [Write.settle, h x hx]
  | cons n rest ih =>
    unfold Fits at h
    unfold Live.settle
    by_cases hn : n.cell = c
    · rw [ite_eq_left hn] at h
      obtain ⟨mine, older, rfl, hmine, howner, hold, hrest⟩ := h
      by_cases ht : n.task = task
      · rw [ite_eq_left ht, hn, fits_none (settle_gone (by simp) rest)]
        intro w hw
        rw [newest_map Write.settle_cell] at hw
        obtain ⟨x, hx, rfl⟩ := Option.map_eq_some_iff.mp hw
        obtain ⟨y, hy, hyc, hn'⟩ := newest_front hmine older
        rw [hn'] at hx
        cases hx
        simp [Write.settle, howner x hy hyc, ht]
      · rw [ite_eq_right ht, ite_eq_right (hn ▸ hc)]
        unfold Fits
        rw [ite_eq_left hn, List.map_append]
        obtain ⟨x, hx, hxc⟩ := hmine
        refine ⟨_, _, rfl, ⟨_, List.mem_map_of_mem hx, by rw [Write.settle_cell, hxc]⟩, ?_, ?_, ih hc hrest⟩
        · intro w hw hwc
          obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hw
          rw [Write.settle_cell] at hwc
          simp [Write.settle, howner y hy hwc, ht]
        · rw [last_settle, hold]
    · rw [ite_eq_right hn] at h
      split
      · exact ih (by simp [hc, Ne.symm hn]) h
      · split
        · exact ih hc h
        · unfold Fits
          rw [ite_eq_right hn]
          exact ih hc h

theorem Law.settle {m : Mem} (h : Law m log) (task : Nat) :
    Law { m with notes := Live.settle task [] m.notes } (log.map (·.settle task)) :=
  ⟨fun c => by rw [last_settle]; exact h.cells c, fun c => settle_fits (by simp) (h.notes c)⟩

variable {task to part : Nat}

theorem Write.give_cell (w : Write) : (w.give task to part).cell = w.cell := by unfold Write.give; (repeat' split) <;> rfl
theorem Write.give_val (w : Write) : (w.give task to part).val = w.val := by unfold Write.give; (repeat' split) <;> rfl
theorem Note.give_cell (n : Note) : (n.give task to part).cell = n.cell := by unfold Note.give; split <;> rfl
theorem Note.give_old (n : Note) : (n.give task to part).old = n.old := by unfold Note.give; split <;> rfl

theorem last_give (log : Log) : last c (log.map (·.give task to part)) = last c log := by
  rw [last_eq, last_eq, newest_map Write.give_cell]
  cases newest c log <;> simp [Write.give_val]

/-- Notes and writes get their new owner together, so they still belong to each other. -/
theorem give_fits {notes : List Note} {log : Log} (h : Fits c notes log) :
    Fits c (notes.map (·.give task to part)) (log.map (·.give task to part)) := by
  induction notes generalizing log with
  | nil =>
    intro w hw
    rw [newest_map Write.give_cell] at hw
    obtain ⟨x, hx, rfl⟩ := Option.map_eq_some_iff.mp hw
    simp [Write.give, h x hx]
  | cons n rest ih =>
    rw [List.map_cons]
    by_cases hn : n.cell = c
    · obtain ⟨mine, older, rfl, ⟨x, hx, hxc⟩, howner, hold, hrest⟩ := (fits_here hn).mp h
      refine (fits_here (by rw [Note.give_cell, hn])).mpr ⟨_, _, List.map_append,
        ⟨_, List.mem_map_of_mem hx, by rw [Write.give_cell, hxc]⟩, ?_, ?_, ih hrest⟩
      · intro w hw hwc
        obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hw
        rw [Write.give_cell] at hwc
        simp only [Write.give, howner y hy hwc, Note.give]
        split <;> simp [howner y hy hwc]
      · rw [last_give, Note.give_old, hold]
    · exact (fits_there (by rwa [Note.give_cell])).mpr (ih ((fits_there hn).mp h))

theorem keep_fits {keep : Cell → Bool} (hc : keep c) {notes : List Note} {log : Log} (h : Fits c notes log) :
    Fits c (notes.filter (keep ·.cell)) (log.filter (keep ·.cell)) := by
  induction notes generalizing log with
  | nil =>
    intro w hw
    rw [newest_filter] at hw
    · exact h w hw
    · intro w hw
      have : w.cell = c := by simpa using List.find?_some hw
      rw [this, hc]
  | cons n rest ih =>
    unfold Fits at h
    split at h
    · next hn =>
      obtain ⟨mine, older, rfl, ⟨x, hx, hxc⟩, howner, hold, hrest⟩ := h
      rw [List.filter_cons, ite_eq_left (by rw [hn, hc])]
      unfold Fits
      rw [ite_eq_left hn, List.filter_append]
      refine ⟨_, _, rfl, ⟨x, List.mem_filter.mpr ⟨hx, by rw [hxc, hc]⟩, hxc⟩, ?_, ?_, ih hrest⟩
      · intro w hw
        exact howner w (List.mem_filter.mp hw).1
      · rw [last_filter, hold]
        intro w hw
        have : w.cell = c := by simpa using List.find?_some hw
        rw [this, hc]
    · next hn =>
      rw [List.filter_cons]
      split
      · unfold Fits
        rw [ite_eq_right hn]
        exact ih h
      · exact ih h

theorem Law.keep {m : Mem} (h : Law m log) (keep : Cell → Bool) (rows : Nat) :
    Law ⟨m.cells.filter (keep ·.1), m.notes.filter (keep ·.cell), rows⟩ (log.filter (keep ·.cell)) := by
  have gone (c : Cell) (hc : keep c = false) : newest c (log.filter (keep ·.cell)) = none := by
    simp only [newest, List.find?_eq_none, List.mem_filter, decide_eq_true_eq]
    intro w hw hwc
    simp [hwc, hc] at hw
  constructor
  · intro c
    rw [look_filter]
    cases hc : keep c with
    | false => simp [last_eq, gone c hc]
    | true =>
      rw [last_filter, h.cells]
      · simp
      · intro w hw
        have : w.cell = c := by simpa using List.find?_some hw
        rw [this, hc]
  · intro c
    cases hc : keep c with
    | true => exact keep_fits hc (h.notes c)
    | false =>
      rw [fits_none]
      · simp [gone c hc]
      · intro n hn hnc
        have := (List.mem_filter.mp hn).2
        simp [hnc, hc] at this

/-- A note for a cell is there exactly while somebody can take back its newest write. -/
theorem noted_held {notes : List Note} {log : Log} (h : Fits c notes log) : notes.any (·.cell = c) = held c log := by
  cases hn : notes.any (·.cell = c) with
  | false =>
    have := (fits_none fun n hm hc => by
      have := List.any_eq_false.mp hn n hm
      simp [hc] at this).mp h
    unfold held
    unfold newest at this
    cases hf : log.find? (·.cell = c) with
    | none => rfl
    | some w => simp [this w hf]
  | true =>
    induction notes with
    | nil => cases hn
    | cons n rest ih =>
      by_cases hc : n.cell = c
      · obtain ⟨mine, older, rfl, hm, ho, _, _⟩ := (fits_here hc).mp h
        obtain ⟨w, hw, hwc, hf⟩ := newest_front hm older
        unfold newest at hf
        simp [held, hf, ho w hw hwc]
      · exact ih ((fits_there hc).mp h) (by simpa [hc] using hn)

theorem Law.first {m : Mem} (h : Law m log) (scope name : Nat) (n : Int) (event : Nat) :
    Law (m.act (.first scope name n)) ((Op.first scope name n).log event log) := by
  simp only [Mem.act, Op.log, noted_held (h.notes (.slot scope name))]
  split
  · exact h
  · next hh =>
    constructor
    · intro d
      simp only [look_put, last, h.cells]
    · intro d
      by_cases hd : d = .slot scope name
      · subst hd
        rw [fits_none]
        · intro w hw
          simp only [newest, List.find?_cons, decide_true] at hw
          cases hw; rfl
        · intro x hx hc
          apply hh
          rw [← noted_held (h.notes (.slot scope name))]
          exact List.any_eq_true.mpr ⟨x, hx, by simp [hc]⟩
      · exact Fits.skip (front := [⟨none, .slot scope name, .num n, none⟩]) (by simpa using Ne.symm hd) (h.notes d)

theorem act_law {m : Mem} (h : Law m log) (event : Nat) (op : Op) : Law (m.act op) (op.log event log) := by
  cases op with
  | write => exact h.write
  | make => exact ⟨h.cells, h.notes⟩
  | back task part => exact h.back fun t p => t = task && part ≤ p
  | settle task => exact h.settle task
  | give task to part => exact ⟨fun c => by simp only [Op.log, last_give]; exact h.cells c, fun c => give_fits (h.notes c)⟩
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

def Write.move (p : Nat → Nat) (w : Write) : Write := { w with cell := w.cell.move p, val := w.val.move p }

theorem move_eq (h : ∀ r, p (p r) = r) (c d : Cell) : c.move p = d ↔ c = d.move p :=
  ⟨fun e => by rw [← e, Cell.move_twice h], fun e => by rw [e, Cell.move_twice h]⟩

theorem look_move (h : ∀ r, p (p r) = r) (c : Cell) (cells : Cells) :
    look c (cells.map fun (c, v) => (c.move p, v.move p)) = (look (c.move p) cells).move p := by
  induction cells with
  | nil => rfl
  | cons x rest ih => simp only [List.map_cons, look, move_eq h, ih]; split <;> rfl

theorem last_move (h : ∀ r, p (p r) = r) (c : Cell) (log : Log) :
    last c (log.map (·.move p)) = (last (c.move p) log).move p := by
  induction log with
  | nil => rfl
  | cons w rest ih => simp only [List.map_cons, last, Write.move, move_eq h] at *; rw [ih]; split <;> rfl

theorem newest_move (h : ∀ r, p (p r) = r) (c : Cell) (log : Log) :
    newest c (log.map (·.move p)) = (newest (c.move p) log).map (·.move p) := by
  unfold newest
  rw [List.find?_map]
  congr 2
  funext w
  simp [Write.move, move_eq h]

theorem fits_move (h : ∀ r, p (p r) = r) {notes : List Note} {log : Log} (hf : Fits (c.move p) notes log) :
    Fits c (notes.map (·.move p)) (log.map (·.move p)) := by
  induction notes generalizing log with
  | nil =>
    intro w hw
    rw [newest_move h] at hw
    obtain ⟨x, hx, rfl⟩ := Option.map_eq_some_iff.mp hw
    exact hf x hx
  | cons n rest ih =>
    rw [List.map_cons]
    by_cases hc : n.cell = c.move p
    · obtain ⟨mine, older, rfl, ⟨x, hx, hxc⟩, howner, hold, hrest⟩ := (fits_here hc).mp hf
      refine (fits_here (n := n.move p) ((move_eq h _ _).mpr hc)).mpr
        ⟨mine.map (·.move p), older.map (·.move p), by simp, ⟨x.move p, List.mem_map_of_mem hx, ?_⟩, ?_, ?_, ih hrest⟩
      · simp [Write.move, move_eq h, hxc]
      · intro w hw hwc
        obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hw
        exact howner y hy ((move_eq h _ _).mp hwc)
      · rw [last_move h, ← hold]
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
        fun c => fits_move (places_twice i j) (h.notes _)⟩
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

/-- **For every order of steps:** a cell holds what the newest write left that wasn't taken back. Without one it holds its
first value, or zero. `Op.log` says what is taken back: after `else undo` all writes of that event, after a bug those since
the task's last pause. -/
theorem state_is_history (m : Module) (steps : List Step) (c : Cell) :
    look c ((Engine.begin m).run steps).mem.cells = last c ((Engine.begin m).history m.begins steps) :=
  (run_law (acts_law ⟨fun _ => rfl, fun _ => by simp [Fits, newest]⟩ 0 _) steps).cells c

/-- So `else undo` leaves in each cell what the newest write of another task put there. -/
theorem undo_leaves_others {m : Mem} (h : Law m log) (task : Nat) (c : Cell) :
    look c (m.act (.back task 0)).cells = last c (log.filter fun w => !w.owner.any (·.1 = task)) := by
  rw [(act_law h 0 _).cells]
  simp only [Op.log]
  congr 2
  funext w
  cases ho : w.owner <;> simp [Write.stays, ho]

end Drip.Live
