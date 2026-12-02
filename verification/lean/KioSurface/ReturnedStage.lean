import KioSurface.Ordinary

namespace Kio.Surface.Ordinary

open Kio.Prime Kio.Surface.Equations

/-- Match a returned universal's body against a monotype. This descent
    handles the existing atomic shapes and matching binary type trees;
    it stops at another universal. The equations all concern one slot. -/
def returnedEquations : Ty → Ty → Option (List Ground)
  | .binary op l r, .binary expected a b =>
    if op = expected then do
      return (← returnedEquations l a) ++ (← returnedEquations r b)
    else none
  | .binary .., _ => none
  | raw, target => do return [(← shape raw, target)]

private theorem fits_append (left right : List Ground) (arg : Ty) :
    fits (left ++ right) arg ↔ fits left arg ∧ fits right arg := by
  constructor
  · intro fit
    exact ⟨fun eq mem => fit eq (List.mem_append.mpr (.inl mem)),
      fun eq mem => fit eq (List.mem_append.mpr (.inr mem))⟩
  · intro ⟨first, second⟩ eq mem
    exact (List.mem_append.mp mem).elim (first eq) (second eq)

/-- The descended equations express the same equality as substitution in
    the original returned type, for every candidate for the one slot. -/
theorem returnedEquations_exact (h : returnedEquations raw target = some eqs) (arg : Ty) :
    fits eqs arg ↔ substAt 0 arg raw = target := by
  induction raw generalizing target eqs with
  | unit | bottom | atom => cases h; simp [fits, Shape.value, substAt]
  | bound i =>
    cases i <;> cases h <;> simp [fits, Shape.value, substAt]
  | all => contradiction
  | binary op l r left right =>
    cases target <;> simp [returnedEquations] at h
    rename_i op' a b
    by_cases same : op = op'
    · subst op'
      cases first : returnedEquations l a <;> simp [first] at h
      cases second : returnedEquations r b <;> simp [second] at h
      subst eqs
      simp [substAt, fits_append, left first, right second]
    · simp [same] at h

/-- The value expression has already been elaborated. A concrete different
    monomorphic target may select exactly one additional type-only stage. -/
def finishReturned (atoms : AtomKinds) (ks : List Kind)
    (completed : Term) (seen : Ty) : Option Ty → Option (Term × Ty)
  | none => some (completed, seen)
  | some target =>
    if seen = target then some (completed, seen)
    else if mono target then
      match seen with
      | .all k raw => do
        let eqs ← returnedEquations raw target
        let arg ← (← selectType eqs)
        if kindOf atoms ks arg = some k then some (.tapp completed arg, target) else none
      | _ => none
    else none

/-- The final stage retains the entire preceding term. Its only possible
    new node is one type application wrapping that term. -/
inductive ReturnedPlacement (completed : Term) (seen : Ty) : Option Ty → Term → Ty → Prop where
  | synth : ReturnedPlacement completed seen none completed seen
  | exact : ReturnedPlacement completed seen (some seen) completed seen
  | specialize : seen = .all k raw → mono target = true → Replaces 0 arg raw target →
      (∀ other, Replaces 0 other raw target → other = arg) →
      ReturnedPlacement completed seen (some target) (.tapp completed arg) target

theorem finishReturned_preserves (typed : HasType atoms ks ctx completed seen)
    (h : finishReturned atoms ks completed seen expected = some (term, result)) :
    HasType atoms ks ctx term result ∧ ReturnedPlacement completed seen expected term result := by
  cases expected with
  | none => cases h; exact ⟨typed, .synth⟩
  | some target =>
    by_cases same : seen = target
    · subst target
      simp [finishReturned] at h
      obtain ⟨rfl, rfl⟩ := h
      exact ⟨typed, .exact⟩
    · by_cases monomorphic : mono target = true
      · cases seen <;> simp [finishReturned, same, monomorphic] at h
        rename_i k raw
        cases equations : returnedEquations raw target <;> simp [equations] at h
        rename_i eqs
        cases selected : selectType eqs <;> simp [selected] at h
        rename_i candidate
        cases candidate <;> simp at h
        rename_i arg
        by_cases proper : kindOf atoms ks arg = some k
        · simp [proper] at h
          obtain ⟨rfl, rfl⟩ := h
          have choice := (selects_iff eqs (some arg)).mp selected
          cases choice with
          | fixed fits unique =>
            have equality := (returnedEquations_exact equations arg).mp fits
            have replaces : Replaces 0 arg raw target := equality ▸ subst_sound 0 arg raw
            exact ⟨.tapp typed (kind_sound arg proper) replaces,
              .specialize rfl monomorphic replaces (fun other h =>
                unique other ((returnedEquations_exact equations other).mpr (subst_complete h)))⟩
        · simp [proper] at h
      · simp [finishReturned, same, monomorphic] at h

/-- When the preceding elaboration was a value call, the retained expression
    is its completed application of the original callee to the original operand. -/
theorem Elaborates.finish_value_call
    (call : Elaborates atoms ks ctx prior (.call f written operand) q seen)
    (finished : finishReturned atoms ks q seen expected = some (term, result)) :
    HasType atoms ks ctx term result ∧ ReturnedPlacement q seen expected term result ∧
      ∃ typeArgument operandTerm domain, q = .app (.tapp f typeArgument) operandTerm ∧
        HasType atoms ks ctx (.tapp f typeArgument) (.binary .arrow domain seen) ∧
        HasType atoms ks ctx operandTerm domain := by
  have completed := call.prime.1
  obtain ⟨typedResult, placement⟩ := finishReturned_preserves completed finished
  refine ⟨typedResult, placement, ?_⟩
  cases call
  cases completed with
  | app callee operandTyped => exact ⟨_, _, _, rfl, callee, operandTyped⟩

end Kio.Surface.Ordinary
