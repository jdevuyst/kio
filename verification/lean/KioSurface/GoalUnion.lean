namespace Kio.Surface.GoalUnion

/-- Number the visible slots of one owner chain by increasing depth,
    then by slot. A smaller number can outlive a larger one. -/
structure Store where
  root : Nat → Nat
  mono : Nat → Bool

def start (m : Nat → Bool) : Store := ⟨id, m⟩

def Valid (s : Store) : Prop :=
  ∀ i, s.root (s.root i) = s.root i ∧ s.root i ≤ i

def link (s : Store) (x y : Nat) : Store :=
  ⟨fun i => if s.root i = y then x else s.root i,
   fun i => if i = x then s.mono x || s.mono y else s.mono i⟩

def join (s : Store) (a b : Nat) : Store :=
  link s (min (s.root a) (s.root b)) (max (s.root a) (s.root b))

theorem oriented (s : Store) (good : Valid s) (x y : Nat)
    (hx : s.root x = x) (le : x ≤ y) : Valid (link s x y) := by
  intro i
  have ⟨fixed, small⟩ := good i
  by_cases h : s.root i = y
  · simp [link, h, hx]
    omega
  · simp [link, h, fixed, small]

theorem valid (s : Store) (good : Valid s) (a b : Nat) : Valid (join s a b) := by
  apply oriented s good _ _ _ (by omega)
  rcases Nat.le_total (s.root a) (s.root b) with h|h
  · rw [Nat.min_eq_left h]; exact (good a).1
  · rw [Nat.min_eq_right h]; exact (good b).1

variable {T : Type} (universal : T → Bool) (v : Nat → T)

/-- The values assigned to all slots, including nonrepresentatives.
    Only a universal at the root of a type violates the restriction. -/
def Models (s : Store) : Prop :=
  ∀ i, v i = v (s.root i) ∧ (universal (v i) = true → s.mono (s.root i) = false)

theorem combine (s : Store) (hx : s.root x = x) (hy : s.root y = y) :
    Models universal v (link s x y) ↔ Models universal v s ∧ v x = v y := by
  constructor
  · intro h
    have eq : v y = v x := by simpa [link, hy] using (h y).1
    refine ⟨?_, eq.symm⟩
    intro i
    have ⟨e, m⟩ := h i
    by_cases iy : s.root i = y
    · simp [link, iy] at e m
      exact ⟨by rw [iy, e, eq], fun p => by rw [iy]; exact (m p).2⟩
    · simp [link, iy] at e m
      refine ⟨e, fun p => ?_⟩
      by_cases ix : s.root i = x
      · have pair : s.mono x = false ∧ s.mono y = false := by simpa [ix] using m p
        rw [ix]; exact pair.1
      · simpa [ix] using m p
  · rintro ⟨h, eq⟩ i
    have ⟨e, m⟩ := h i
    constructor
    · simp only [link]; split
      · rename_i ixy
        rw [e, ixy, eq]
      · exact e
    · intro p
      have both (k : v i = v x) : (s.mono x || s.mono y) = false := by
        have ax := (h x).2 (k ▸ p)
        have ay := (h y).2 (eq ▸ (show universal (v x) = true from k ▸ p))
        simp [hx] at ax
        simp [hy] at ay
        simp [ax, ay]
      by_cases iy : s.root i = y
      · simpa [link, iy] using both (by rw [e, iy, eq])
      by_cases ix : s.root i = x
      · simpa [link, iy, ix] using both (by rw [e, ix])
      · simpa [link, iy, ix] using m p

theorem equation (s : Store) (good : Valid s) (a b : Nat) :
    Models universal v (join s a b) ↔ Models universal v s ∧ v a = v b := by
  unfold join
  rcases Nat.le_total (s.root a) (s.root b) with h|h
  · rw [Nat.min_eq_left h, Nat.max_eq_right h,
      combine universal v s (good a).1 (good b).1]
    exact and_congr_right fun m => by rw [← (m a).1, ← (m b).1]
  · rw [Nat.min_eq_right h, Nat.max_eq_left h,
      combine universal v s (good b).1 (good a).1]
    exact and_congr_right fun m => by rw [← (m a).1, ← (m b).1, eq_comm]

abbrev Edge := Nat × Nat

def solve : Store → List Edge → Store
  | s, [] => s
  | s, (a, b) :: es => solve (join s a b) es

theorem exactSolutions (s : Store) (good : Valid s) (es : List Edge) :
    Valid (solve s es) ∧
    (Models universal v (solve s es) ↔ Models universal v s ∧
      ∀ e ∈ es, v e.1 = v e.2) := by
  induction es generalizing s with
  | nil => simp [solve, good]
  | cons e es ih =>
    obtain ⟨validity, solutions⟩ := ih _ (valid s good e.1 e.2)
    refine ⟨validity, ?_⟩
    rw [solve, solutions, equation universal v _ good]
    simp [and_assoc]

theorem initial (m : Nat → Bool) : Valid (start m) := by
  intro i; simp [start]

theorem permutation (m : Nat → Bool) (es fs : List Edge) (p : es.Perm fs) :
    Models universal v (solve (start m) es) ↔ Models universal v (solve (start m) fs) := by
  rw [(exactSolutions universal v _ (initial m) es).2,
      (exactSolutions universal v _ (initial m) fs).2]
  simp only [p.mem_iff]

/-- Project a transaction onto one map key. Absence of a saved value
    differs from saving the original absence of a binding. -/
structure Entry (α : Type) where
  now : Option α
  undo : Option (Option α)

def write (e : Entry T) (value : T) : Entry T :=
  ⟨some value, e.undo.or (some e.now)⟩

def rollback (e : Entry T) : Option T := e.undo.getD e.now

theorem restore (e : Entry T) (changes : List T) :
    rollback (changes.foldl write e) = rollback e := by
  induction changes generalizing e with
  | nil => rfl
  | cons a rest ih =>
    rw [List.foldl_cons, ih]
    cases e with
    | mk now previous => cases previous <;> rfl

theorem transaction (before : Option T) (changes : List T) :
    rollback (changes.foldl write ⟨before, none⟩) = before := by
  rw [restore]; rfl

end Kio.Surface.GoalUnion
