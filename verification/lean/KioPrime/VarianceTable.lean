import KioPrime.Variance

namespace Kio.Prime.Positivity

def Included (a b : Variance) : Prop := ∀ s, admits a s = true → admits b s = true

theorem included_refl (v : Variance) : Included v v := fun _ h => h

theorem included_trans (h : Included a b) (k : Included b c) : Included a c :=
  fun s hs => k s (h s hs)

theorem join_mono (h : Included a a') (k : Included b b') : Included (join a b) (join a' b') :=
  fun s hs => (join_iff _ _ _).mpr (((join_iff _ _ _).mp hs).imp (h s) (k s))

theorem compose_mono (h : Included a a') (k : Included b b') :
    Included (compose a b) (compose a' b') := by
  intro s hs
  obtain ⟨l, r, hl, hr, eq⟩ := (compose_iff _ _ _).mp hs
  exact (compose_iff _ _ _).mpr ⟨l, r, h _ hl, k _ hr, eq⟩

theorem infer_mono {p q : Slots Op}
    (slots : ∀ op, Included (p op).1 (q op).1 ∧ Included (p op).2 (q op).2)
    (e : Payload Member Op) : Included (infer p e) (infer q e) := by
  induction e with
  | fixed | member => apply included_refl
  | node op l r hl hr => exact join_mono (compose_mono (slots op).1 hl) (compose_mono (slots op).2 hr)

abbrev Table := List Variance
inductive Below : Table → Table → Prop where
  | nil : Below [] []
  | cons : Included a b → Below xs ys → Below (a :: xs) (b :: ys)

private theorem belowRefl (t : Table) : Below t t := by
  induction t with
  | nil => exact .nil
  | cons x _ ih => exact .cons (included_refl x) ih

private theorem belowTrans (h : Below a b) (k : Below b c) : Below a c := by
  induction h generalizing c with
  | nil => exact k
  | cons hab _ ih => cases k with | cons hbc tail => exact .cons (included_trans hab hbc) (ih tail)

private def missing : Variance → Nat
  | .unused => 2
  | .pos | .neg => 1
  | .inv => 0

def remaining : Table → Nat
  | [] => 0
  | v :: vs => missing v + remaining vs

private theorem slot_rank (h : Included a b) : missing b ≤ missing a ∧
    (missing b = missing a → a = b) := by
  have hp := h .pos
  have hn := h .neg
  cases a <;> cases b <;> simp_all [admits, missing]

theorem table_rank (h : Below a b) :
    remaining b ≤ remaining a ∧ (remaining b = remaining a → a = b) := by
  induction h with
  | nil => exact ⟨Nat.le_refl _, fun _ => rfl⟩
  | cons hab _ ih =>
    obtain ⟨one, same⟩ := slot_rank hab
    obtain ⟨rest, equal⟩ := ih
    simp only [remaining]
    constructor
    · omega
    · intro h
      rw [same (by omega), equal (by omega)]

private theorem sandwich (h : Below a b) (k : Below b a) : a = b :=
  (table_rank h).2 (Nat.le_antisymm (table_rank h).1 (table_rank k).1)

def addSigns : Nat → Variance → Table → Table
  | _, _, [] => []
  | 0, v, h :: t => join h v :: t
  | i+1, v, h :: t => h :: addSigns i v t

private theorem add_grows (i : Nat) (v : Variance) (t : Table) : Below t (addSigns i v t) := by
  induction t generalizing i with
  | nil => cases i <;> exact .nil
  | cons x xs ih =>
    cases i with
    | zero => exact .cons (fun s h => (join_iff _ _ _).mpr (.inl h)) (belowRefl xs)
    | succ j => exact .cons (included_refl x) (ih j)

private theorem add_mono (h : Below a b) (hv : Included v w) (i : Nat) :
    Below (addSigns i v a) (addSigns i w b) := by
  induction h generalizing i with
  | nil => cases i <;> exact .nil
  | cons head tail ih =>
    cases i with
    | zero => exact .cons (join_mono head hv) tail
    | succ j => exact .cons head (ih j)

/-- Each declaration/parameter slot is updated from the table visible at
    that visit, including updates from earlier declarations in this sweep. -/
abbrev Equations := Nat → Table → Variance

def sweep (rhs : Equations) : List Nat → Table → Table
  | [], t => t
  | i :: jobs, t => sweep rhs jobs (addSigns i (rhs i t) t)

theorem sweep_grows (rhs : Equations) (jobs : List Nat) (t : Table) :
    Below t (sweep rhs jobs t) := by
  induction jobs generalizing t with
  | nil => exact belowRefl t
  | cons i _ ih => exact belowTrans (add_grows i _ t) (ih _)

theorem sweep_stable (rhs : Equations) (jobs : List Nat) (t : Table) :
    sweep rhs jobs t = t ↔ ∀ i ∈ jobs, addSigns i (rhs i t) t = t := by
  induction jobs generalizing t with
  | nil => simp [sweep]
  | cons i jobs ih =>
    constructor
    · intro eq
      have upper := sweep_grows rhs jobs (addSigns i (rhs i t) t)
      change sweep rhs jobs (addSigns i (rhs i t) t) = t at eq
      rw [eq] at upper
      have stable := (sandwich (add_grows i _ t) upper).symm
      rw [stable] at eq
      intro j hj
      rcases List.mem_cons.mp hj with same | later
      · subst j; exact stable
      · exact (ih t).mp eq j later
    · intro h
      simp only [sweep, h i List.mem_cons_self]
      exact (ih t).mpr fun j hj => h j (List.mem_cons_of_mem _ hj)

def solve (rhs : Equations) (jobs : List Nat) (t : Table) : Table :=
  if _h : sweep rhs jobs t = t then t else solve rhs jobs (sweep rhs jobs t)
termination_by remaining t
decreasing_by
  obtain ⟨le, same⟩ := table_rank (sweep_grows rhs jobs t)
  exact Nat.lt_of_le_of_ne le (fun eq => _h (same eq).symm)

theorem solve_extends (rhs : Equations) (jobs : List Nat) (t : Table) :
    Below t (solve rhs jobs t) := by
  fun_induction solve with
  | case1 => apply belowRefl
  | case2 t _ ih => exact belowTrans (sweep_grows rhs jobs t) ih

theorem remaining_unused (n : Nat) : remaining (List.replicate n .unused) = 2 * n := by
  induction n with
  | zero => rfl
  | succ n ih => simp [List.replicate_succ, remaining, missing, ih, Nat.mul_succ, Nat.add_comm]

theorem Below.same_length (h : Below a b) : a.length = b.length := by
  induction h with
  | nil => rfl
  | cons _ _ ih => exact congrArg Nat.succ ih

theorem solve_stable (rhs : Equations) (jobs : List Nat) (t : Table) :
    ∀ i ∈ jobs, addSigns i (rhs i (solve rhs jobs t)) (solve rhs jobs t) = solve rhs jobs t := by
  fun_induction solve with
  | case1 t h => exact (sweep_stable rhs jobs t).mp h
  | case2 _ _ ih => exact ih

private theorem sweep_mono (rhs : Equations) (mono : ∀ i a b, Below a b → Included (rhs i a) (rhs i b))
    (jobs : List Nat) (h : Below a b) : Below (sweep rhs jobs a) (sweep rhs jobs b) := by
  induction jobs generalizing a b with
  | nil => exact h
  | cons i _ ih => exact ih (add_mono h (mono i _ _ h) i)

theorem solve_least_above (rhs : Equations)
    (mono : ∀ i a b, Below a b → Included (rhs i a) (rhs i b))
    (jobs : List Nat) (bound : Table)
    (stable : ∀ i ∈ jobs, addSigns i (rhs i bound) bound = bound)
    (t : Table) (h : Below t bound) : Below (solve rhs jobs t) bound := by
  fun_induction solve with
  | case1 => exact h
  | case2 t _ ih =>
    apply ih
    have upper := sweep_mono rhs mono jobs h
    rwa [(sweep_stable rhs jobs bound).mpr stable] at upper

theorem unused_below (bound : Table) : Below (List.replicate bound.length .unused) bound := by
  induction bound with
  | nil => exact .nil
  | cons x xs ih =>
    exact .cons (fun s h => by cases s <;> cases h) ih

end Kio.Prime.Positivity
