import KioPrime.Simulation

namespace Kio.Prime.Normalization
open Expr Candidate

/-- A constructor consumes a spine of proper types. A proper type is read
    at the empty spine. Quantifying over all families includes every
    interpretation of the specified arity, even at impredicative uses. -/
abbrev Family := List Candidate → Candidate
abbrev Env := Nat → Family
def trivial : Family := fun _ => top

def combine (op : Form) (l r : Family) : Family :=
  match op with
  | .arrow => fun _ => arrow (l []) (r [])
  | .product => fun _ => both (l []) (r [])
  | .sum => fun _ => either (l []) (r [])
  | .apply => fun args => l (r [] :: args)

def interpret (atoms : Env) (ρ : Env) : Ty → Family
  | .unit => trivial
  | .bottom => fun _ => meet id
  | .atom i => atoms i
  | .bound i => ρ i
  | .binary op l r => combine op (interpret atoms ρ l) (interpret atoms ρ r)
  | .all _ b => fun _ => forallC fun x : Family => interpret atoms (cons x ρ) b []

def Inserted (ρ τ : Env) (i : Nat) (x : Family) : Prop :=
  τ i = x ∧ (∀ j, j < i → τ j = ρ j) ∧ ∀ j, i ≤ j → τ (j+1) = ρ j

theorem Inserted.head (ρ : Env) (x : Family) : Inserted ρ (cons x ρ) 0 x :=
  ⟨rfl, fun _ h => False.elim (Nat.not_lt_zero _ h), fun _ _ => rfl⟩

theorem Inserted.next (h : Inserted ρ τ i x) (y : Family) :
    Inserted (cons y ρ) (cons y τ) (i+1) x := by
  refine ⟨h.1, ?_, ?_⟩
  · intro j lt
    cases j with
    | zero => rfl
    | succ j => exact h.2.1 j (Nat.lt_of_succ_lt_succ lt)
  · intro j le
    cases j with
    | zero => exact False.elim (Nat.not_succ_le_zero _ le)
    | succ j => exact h.2.2 j (Nat.le_of_succ_le_succ le)

theorem interp_lift (a : Env) (t : Ty) (h : Inserted ρ τ i x) :
    interpret a τ (liftAt i t) = interpret a ρ t := by
  induction t generalizing ρ τ i with
  | unit | bottom | atom => rfl
  | bound j =>
    by_cases lt : j < i
    · simpa [liftAt, lt, interpret] using h.2.1 j lt
    · simpa [liftAt, lt, interpret] using h.2.2 j (Nat.le_of_not_lt lt)
  | binary _ _ _ left right => simp only [liftAt, interpret, left h, right h]
  | all _ _ ih =>
    simp only [liftAt, interpret]
    funext args
    apply congrArg forallC
    funext y
    rw [ih (h.next y)]

theorem interp_subst (a : Env) (t u : Ty) (h : Inserted ρ τ i (interpret a ρ u)) :
    interpret a ρ (substAt i u t) = interpret a τ t := by
  induction t generalizing ρ τ i u with
  | unit | bottom | atom => rfl
  | bound j =>
    by_cases eq : j = i
    · subst j; simpa [substAt, interpret] using h.1.symm
    by_cases lt : i < j
    · have prev := h.2.2 (j-1) (Nat.le_sub_one_of_lt lt)
      rw [Nat.sub_add_cancel (Nat.le_trans (Nat.succ_pos i) lt)] at prev
      simpa [substAt, eq, lt, interpret] using prev.symm
    · simpa [substAt, eq, lt, interpret] using (h.2.1 j (Nat.lt_of_le_of_ne (Nat.le_of_not_lt lt) eq)).symm
  | binary _ _ _ left right => simp only [substAt, interpret, left u h, right u h]
  | all _ _ ih =>
    simp only [substAt, interpret]
    funext args
    apply congrArg forallC
    funext y
    have under := h.next y
    rw [← interp_lift a u (Inserted.head ρ y)] at under
    rw [ih _ under]

end Kio.Prime.Normalization
