import KioPrime.ResolvedCore

open Kio.Prime Kio.Prime.Normalization Kio.Prime.Positivity

-- Nest[A] = A | Nest[Nest[A]]. The recursive argument is computed by
-- the same family. Both the family and its input move covariantly.
private inductive Op where | nested | sum

private def slots : Slots Op := fun _ => (.pos, .pos)
private def constructors : Interpretation Op (Indexed Incl) slots Indexed.Below where
  fixed _ := ⟨id, fun h => h⟩
  operator
    | .sum, f, g => ⟨fun i => Candidate.either (f.get i) (g.get i),
        fun h => either_mono (f.respects h) (g.respects h)⟩
    | .nested, f, g => ⟨fun i => f.get (g.get i), fun h => f.respects (g.respects h)⟩
  respects := by
    intro op x y a b l r i
    have xy : Indexed.Below x y := l .pos rfl
    have ab : Indexed.Below a b := r .pos rfl
    cases op with
    | sum => exact either_mono (xy i) (ab i)
    | nested => exact Indexed.reindex (x := x) (y := y) (i := a.get i) (j := b.get i) xy (ab i)

private def nest (_ : Unit) : Payload Unit Op :=
  .node .sum (.fixed 0) (.node .nested (.member ()) (.member ()))

example : ∃ x : Indexed Incl, ∀ i, Candidate.either i (x.get (x.get i)) = x.get i := by
  obtain ⟨x, hx⟩ := positiveComponent constructors nest (fun _ => rfl)
  exact ⟨x (), fun i => (hx () i).1⟩

-- A polymorphic identity specialized at its own type under a lambda.
private def identityType := Ty.all .star (.binary .arrow (.bound 0) (.bound 0))
private def identityTerm := Term.tlam .star (.lam (.bound 0) (.var 0))
private def trial := Term.lam .unit (.tapp identityTerm identityType)
example : Acc (fun u v => CompatibleStep v u) trial :=
  strongNormalization (infer_sound (atoms := fun _ => none) (ks := []) (ctx := [])
    (t := .binary .arrow .unit (.binary .arrow identityType identityType)) trial rfl)

#print axioms Expr.Step.substitute
#print axioms simulation
#print axioms Candidate.introArrow
#print axioms interp_subst
#print axioms fundamental
#print axioms strongNormalization
#print axioms closedEvaluation
#print axioms Normalization.noClosedBottom
#print axioms linkedNormalization
#print axioms hidden_mono
#print axioms erase_expose
#print axioms Checked.substitution
#print axioms CoreStep.preserves
#print axioms Checked.normalizes
#print axioms positiveComponent

def main : IO Unit := pure ()
