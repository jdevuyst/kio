import KioPrime.Opening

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

-- The inner call supplies a pair to the outer host operation. Only the
-- second reply has the result type of the entire expression.
private def product := Ty.binary .product .unit .unit
private def given := [Ty.binary .arrow product .unit, Ty.binary .arrow .unit product]

example : Execution.Steps (Host.Exchange (fun _ => none) given)
    (.app (.var 0) (.app (.var 1) .unit)) .unit := by
  refine .next (.answer (c := fun v => .app (.var 0) v) (a := .unit) (b := product)
    (.argument (.supplied .item) .hole) .item .unit (.var rfl)
    (.pair .unit .unit) (.pair .unit .unit)) ?_
  exact .next (.answer (c := fun t => t) (a := product) (b := .unit)
    .hole .item (.pair .unit .unit) (.var rfl) .unit .unit) .done

example : Execution.Steps Host.Local
    (waiting (Nominal.invoke hidden [.unit, .bottom] (.var 1) .unit (.var 0)))
    (waiting (.app (.tapp (.tapp (.var 0) .unit) .bottom) (.var 1))) :=
  Nominal.opensExactly (p := hidden) (a := .unit) (us := [.unit, .bottom]) (v := .var 1)
    (c := waiting) (.rhs (.pairRight .unit .hole)) (.supplied .item)

#print axioms Nominal.witnesses
#print axioms Nominal.opensExactly
#print axioms Nominal.receive
#print axioms Host.loaded
#print axioms Host.maintained
#print axioms Host.segment
#print axioms Host.client
#print axioms Host.hiddenReply
#print axioms Host.safety
#print axioms Host.resume
#print axioms Host.noBottomReply
#print axioms Nominal.Opens.specialize
#print axioms Nominal.projectPreserves
#print axioms Nominal.directPreserves

def main : IO Unit := pure ()
