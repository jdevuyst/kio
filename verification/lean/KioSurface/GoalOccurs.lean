namespace Kio.Surface.GoalOccurs

abbrev Graph := Nat → List Nat

def Ranked (g : Graph) (rank : Nat → Nat) := ∀ x, ∀ y ∈ g x, rank y < rank x

inductive Reaches (g : Graph) (needle : Nat) : Nat → Prop where
  | same : Reaches g needle needle
  | via : y ∈ g x → Reaches g needle y → Reaches g needle x

/-- The fuel expresses the height bound supplied by an acyclic input.
    The initial candidate can have several incomparable roots. -/
def search (g : Graph) (needle : Nat) : Nat → List Nat → Nat → Bool
  | 0, _, x => x == needle
  | n+1, path, x =>
    x == needle || (!path.contains x && (g x).any (search g needle n (x :: path)))

theorem path {g : Graph} (good : Ranked g rank) (needle : Nat) (n : Nat)
    (depth : rank x ≤ n) (fresh : ∀ p ∈ seen, rank x < rank p) :
    search g needle n seen x = true ↔ Reaches g needle x := by
  induction n generalizing x seen with
  | zero =>
    simp only [search, beq_iff_eq]
    constructor
    · rintro rfl; exact .same
    · intro r
      cases r with
      | same => rfl
      | via h _ => have := good _ _ h; omega
  | succ n ih =>
    have free : x ∉ seen := fun h => Nat.lt_irrefl _ (fresh x h)
    simp [search, free, List.any_eq_true]
    constructor
    · rintro (rfl|⟨y, hy, found⟩)
      · exact .same
      · have small := good _ _ hy
        apply Reaches.via hy
        apply (ih (by omega) _).mp found
        intro p hp
        rcases List.mem_cons.mp hp with rfl|tail
        · exact small
        · exact Nat.lt_trans small (fresh _ tail)
    · intro r
      cases r with
      | same => exact Or.inl rfl
      | via hy r =>
        have small := good _ _ hy
        refine Or.inr ⟨_, hy, (ih (by omega) ?_).mpr r⟩
        intro p hp
        rcases List.mem_cons.mp hp with rfl|tail
        · exact small
        · exact Nat.lt_trans small (fresh _ tail)

def assign (g : Graph) (needle : Nat) (refs : List Nat) : Graph :=
  fun x => if x = needle then refs else g x

theorem necessary {g : Graph} (empty : g needle = [])
    (after : Ranked (assign g needle refs) h) (r : Reaches g needle x) :
    h needle ≤ h x := by
  induction r with
  | same => exact Nat.le_refl _
  | @via x y edge _ ih =>
    have neq : x ≠ needle := by rintro rfl; simp [empty] at edge
    exact Nat.le_trans ih (Nat.le_of_lt (after x y (by simpa [assign, neq] using edge)))

theorem sufficient {g : Graph} (good : Ranked g rank)
    (depth : ∀ x ∈ refs, rank x ≤ n)
    (absent : ∀ x ∈ refs, ¬Reaches g needle x) :
    ∃ h, Ranked (assign g needle refs) h := by
  classical
  refine ⟨fun i => rank i + if Reaches g needle i then n+1 else 0, ?_⟩
  intro x y edge
  by_cases self : x = needle
  · subst x
    simp [assign] at edge
    simp [absent y edge, Reaches.same]
    have := depth y edge
    omega
  · simp [assign, self] at edge
    have strict := good x y edge
    by_cases child : Reaches g needle y
    · have parent := Reaches.via edge child
      simp [child, parent, strict]
    · simp [child]
      split <;> omega

theorem safe {g : Graph} (good : Ranked g rank) (empty : g needle = [])
    (depth : ∀ x ∈ refs, rank x ≤ n) :
    refs.any (search g needle n []) = false ↔ ∃ h, Ranked (assign g needle refs) h := by
  rw [List.any_eq_false]
  constructor
  · intro absent
    apply sufficient good depth
    intro x edge r
    have hit := (path good needle n (depth x edge) (seen := []) (by simp)).mpr r
    simp [absent x edge] at hit
  · rintro ⟨h, after⟩ x edge
    cases hs : search g needle n [] x with
    | false => simp
    | true =>
      have r := (path good needle n (depth x edge) (seen := []) (by simp)).mp hs
      have lo := necessary empty after r
      have hi := after needle x (by simpa [assign] using edge)
      omega

end Kio.Surface.GoalOccurs
