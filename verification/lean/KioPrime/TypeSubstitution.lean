import KioPrime.Types

namespace Kio.Prime

/-! Index laws used to transport typing derivations through head reductions. -/

/-- Insert two kind binders in either order, adjusting the second insertion index. -/
theorem lift_commute (t : Ty) (i j : Nat) (order : i ≤ j) :
    liftAt i (liftAt j t) = liftAt (j+1) (liftAt i t) := by
  induction t generalizing i j with
  | unit | bottom | atom => rfl
  | bound n =>
    by_cases before : n < i
    · have beforeJ : n < j := by omega
      have beforeNext : n < j + 1 := by omega
      simp [liftAt, before, beforeJ, beforeNext]
    · by_cases between : n < j
      · simp [liftAt, before, between]
      · have after : ¬ n + 1 < i := by omega
        simp [liftAt, before, between, after]
  | binary _ _ _ l r => simp only [liftAt, l _ _ order, r _ _ order]
  | all _ _ ih => simp only [liftAt, ih _ _ (Nat.succ_le_succ order)]

/-- Adding a kind binder beyond a substitution slot has the same effect
    before and after that slot is removed. -/
theorem lift_subst (t : Ty) (slot cutoff : Nat) (arg : Ty) (order : slot ≤ cutoff) :
    liftAt cutoff (substAt slot arg t) =
      substAt slot (liftAt cutoff arg) (liftAt (cutoff+1) t) := by
  induction t generalizing slot cutoff arg with
  | unit | bottom | atom => rfl
  | bound i =>
    by_cases same : i = slot
    · subst i
      simp [liftAt, substAt, Nat.lt_succ_of_le order]
    · by_cases before : i < slot
      · have retained : i < cutoff := by omega
        have retainedNext : i < cutoff+1 := by omega
        simp [liftAt, substAt, same, retained, retainedNext, Nat.not_lt_of_ge (Nat.le_of_lt before)]
      · by_cases retained : i < cutoff+1
        · have after : slot < i := by omega
          have shifted : i-1 < cutoff := by omega
          simp [liftAt, substAt, same, after, retained, shifted]
        · have after : slot < i := by omega
          have shifted : ¬ i-1 < cutoff := by omega
          have newAfter : slot < i+1 := by omega
          have restored : i - 1 + 1 = i := by omega
          simp [liftAt, substAt, same, after, retained, shifted, newAfter,
            Nat.ne_of_gt newAfter, restored]
  | binary _ _ _ l r => simp only [liftAt, substAt, l _ _ _ order, r _ _ _ order]
  | all _ _ ih =>
    simp only [liftAt, substAt]
    rw [ih _ _ _ (Nat.succ_le_succ order), lift_commute arg 0 cutoff (Nat.zero_le _)]

/-- Substitution removes its own freshly inserted slot under any number of
    nested binders. Other ambient references therefore retain their identity. -/
theorem subst_lift (t : Ty) (s : Nat) (arg : Ty) :
    substAt s arg (liftAt s t) = t := by
  induction t generalizing s arg with
  | unit | bottom | atom => rfl
  | bound i =>
    by_cases h : i < s
    · simp [liftAt, substAt, h, Nat.ne_of_lt h, Nat.not_lt_of_ge (Nat.le_of_lt h)]
    · have h₁ : i + 1 ≠ s := by omega
      have h₂ : s < i + 1 := by omega
      simp [liftAt, substAt, h, h₁, h₂]
  | binary _ _ _ l r => simp only [liftAt, substAt, l, r]
  | all _ _ ih => simp only [liftAt, substAt, ih]

/-- Insert a kind binder at or before the slot being removed. -/
theorem lift_subst_before (t : Ty) (slot cutoff : Nat) (arg : Ty) (order : cutoff ≤ slot) :
    liftAt cutoff (substAt slot arg t) =
      substAt (slot+1) (liftAt cutoff arg) (liftAt cutoff t) := by
  induction t generalizing slot cutoff arg with
  | unit | bottom | atom => rfl
  | bound i =>
    by_cases same : i = slot
    · subst i
      simp [liftAt, substAt, Nat.not_lt_of_ge order]
    · by_cases before : i < cutoff
      · have preSlot : ¬ slot < i := by omega
        have preNewSlot : ¬ slot+1 < i := by omega
        have other : i ≠ slot+1 := by omega
        simp [liftAt, substAt, same, before, preSlot, preNewSlot, other]
      · by_cases after : slot < i
        · have decremented : ¬ i-1 < cutoff := by omega
          have shifted : i-1+1 = i := by omega
          simp [liftAt, substAt, same, before, after, decremented, shifted]
        · simp [liftAt, substAt, same, before, after]
  | binary _ _ _ l r => simp only [liftAt, substAt, l _ _ _ order, r _ _ _ order]
  | all _ _ ih =>
    simp only [liftAt, substAt]
    rw [ih _ _ _ (Nat.succ_le_succ order), lift_commute arg 0 cutoff (Nat.zero_le _)]

/-- Substitute into a type application result, or into its function body and
    type argument before contracting; both orders preserve the binder indices. -/
theorem subst_commute (t : Ty) (inner outer : Nat) (a b : Ty) (order : inner ≤ outer) :
    substAt outer b (substAt inner a t) =
      substAt inner (substAt outer b a) (substAt (outer+1) (liftAt inner b) t) := by
  induction t generalizing inner outer a b with
  | unit | bottom | atom => rfl
  | bound i =>
    by_cases same : i = inner
    · subst i
      have other : inner ≠ outer+1 := by omega
      have before : ¬ outer+1 < inner := by omega
      simp [substAt, other, before]
    · by_cases selected : i = outer+1
      · subst i
        simp [substAt, same, Nat.lt_succ_of_le order, subst_lift]
      · by_cases before : i < inner
        · have notOuter : i ≠ outer := by omega
          have notAfter : ¬ outer < i := by omega
          have beforeNext : ¬ outer+1 < i := by omega
          simp [substAt, same, selected, Nat.not_lt_of_ge (Nat.le_of_lt before), notOuter,
            notAfter, beforeNext]
        · by_cases after : outer+1 < i
          · have first : inner < i := by omega
            have second : outer < i-1 := by omega
            have third : inner < i-1 := by omega
            simp [substAt, same, selected, after, first, second, third,
              Nat.ne_of_gt second, Nat.ne_of_gt third]
          · have first : inner < i := by omega
            have second : ¬ outer < i-1 := by omega
            have other : i-1 ≠ outer := by omega
            simp [substAt, same, selected, after, first, second, other]
  | binary _ _ _ l r => simp only [substAt, l _ _ _ _ order, r _ _ _ _ order]
  | all _ _ ih =>
    simp only [substAt]
    rw [ih _ _ _ _ (Nat.succ_le_succ order), ← lift_subst_before a outer 0 b (Nat.zero_le _),
      ← lift_commute b 0 inner (Nat.zero_le _)]

end Kio.Prime
