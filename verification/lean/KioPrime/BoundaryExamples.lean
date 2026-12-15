import KioPrime.Nominal

open Kio.Prime

-- Specialize a polymorphic host function and wait for its reply before
-- binding the second component of a pair.
private def idTy := Ty.all .star (.binary .arrow (.bound 0) (.bound 0))
private def externalCall := Term.app (.tapp (.var 0) .unit) .unit
private def waiting (e : Term) := Term.letE (.pair .unit e) (.var 0)

example : Host.Call externalCall := .invoke (.specialize .item) .unit

example : HasType (fun _ => none) [] [idTy] (waiting .unit) (.binary .product .unit .unit) := by
  exact Host.resume (c := waiting) (f := .tapp (.var 0) .unit) (x := .unit) (a := .unit)
    (.rhs (.pairRight .unit .hole)) (infer_sound _ rfl) (infer_sound _ rfl) .unit

-- The outer witness is the payload type. The inner witness is distinct.
-- The payload's original slot must pass under the new continuation slot.
private def hidden := Nominal.Payload.bind .star (.bind .star (.body (.bound 1)))
example : Nominal.Opens (fun _ => none) [] hidden [.unit, .bottom] .unit :=
  .supply .unit (.supply .bottom .done)
example : infer (fun _ => none) [] [.unit]
    (Nominal.expose hidden [.unit, .bottom] (.var 0)) = some (Nominal.answer hidden) := rfl

#print axioms Host.safety
#print axioms Host.resume
#print axioms Host.noBottomReply
#print axioms Nominal.Opens.specialize
#print axioms Nominal.projectPreserves
#print axioms Nominal.directPreserves

def main : IO Unit := pure ()
