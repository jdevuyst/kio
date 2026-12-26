namespace Kio.Surface.Schedule

/-- Levels are zero-based. Reporting a failure keeps its own level
    and discards every later one. -/
def stop (limit failedLevel : Nat) : Nat := min limit (failedLevel + 1)

theorem keep (limit failedLevel level : Nat) :
    level < stop limit failedLevel ↔ level < limit ∧ level ≤ failedLevel := by
  unfold stop
  omega

variable {M : Type} (level : M → Nat) (imports : M → List M)
  (failed : M → Prop)

/-- Reference behavior of the serial checker. It visits an entire level
    before deciding whether to advance. -/
def serial (m : M) : Prop := ∀ p, level p < level m → ¬ failed p

/-- Work that remains visible once the workers have joined. A check may
    already have finished beyond the first failing level. -/
def retained (done : M → Prop) (m : M) : Prop :=
  ∀ p, done p → level p < level m → ¬ failed p

theorem release (done : M → Prop) (m : M)
    (earlier : ∀ p ∈ imports m, level p < level m)
    (visible : retained level failed done m)
    (complete : ∀ p ∈ imports m, done p) :
    ∀ p ∈ imports m, done p ∧ ¬ failed p := by
  intro p edge
  exact ⟨complete p edge, visible p (complete p edge) (earlier p edge)⟩

/-- For an uncancelled run, assume that every edge goes to a lower level
    and that a retained job with all providers complete and successful
    eventually finishes. No ordering of independent tasks is assumed. -/
theorem complete (done : M → Prop)
    (earlier : ∀ m, ∀ p ∈ imports m, level p < level m)
    (progress : ∀ m, retained level failed done m →
      (∀ p ∈ imports m, done p ∧ ¬ failed p) → done m)
    (m : M) (visible : retained level failed done m) : done m := by
  induction bound : level m using Nat.strongRecOn generalizing m with
  | ind n ih =>
    apply progress m visible
    apply release level imports failed done m (earlier m) visible
    intro p edge
    have lower := earlier m p edge
    apply ih (level p) (by omega) p
    · intro q finished lt
      exact visible q finished (Nat.lt_trans lt lower)
    · rfl

theorem same_prefix (done : M → Prop)
    (earlier : ∀ m, ∀ p ∈ imports m, level p < level m)
    (progress : ∀ m, retained level failed done m →
      (∀ p ∈ imports m, done p ∧ ¬ failed p) → done m)
    (m : M) :
    (done m ∧ retained level failed done m) ↔ serial level failed m := by
  constructor
  · rintro ⟨_, visible⟩ p lt
    have prior : retained level failed done p :=
      fun q finished h => visible q finished (Nat.lt_trans h lt)
    exact visible p (complete level imports failed done earlier progress p prior) lt
  · intro before
    have visible : retained level failed done m := fun p _ lt => before p lt
    exact ⟨complete level imports failed done earlier progress m visible, visible⟩

end Kio.Surface.Schedule
