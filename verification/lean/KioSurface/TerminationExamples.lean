import KioSurface.StructuralPrograms

open Kio.StructuralRecursion

#print axioms firstFault
#print axioms edgeAccepts
#print axioms computesFold
#print axioms approx_eq_invoke
#print axioms computesEnter
#print axioms Programs.fundamental

namespace Checks

private def sizes : Measures (Option Nat) where
  initial := fun f => some (f.getD 1)
  recursive := id

-- The same incomplete handle starts a fresh helper but fails as a callback argument.
private def immediate : Step (Option Nat) Unit Nat := fun _ _ _ => ret 7
example : enter sizes (fun _ => 0) immediate none () = ret 7 := by decide +kernel
example : enter sizes (fun _ => 0) (fun _ _ cb => cb none ()) none () =
    signal (fun _ => 0) .recursive := by decide +kernel

-- An API-supplied root below current must still constrain a recursive edge.
example : edge sizes 2 5 (some 3) = .error .rootBound := rfl
example : edge sizes 2 2 (some 2) = .error .currentBound := rfl

private def arity : Measures Nat := ⟨some, some⟩

-- Two sibling calls are made from an inner invocation with a larger fresh root.
private def nested : Step Nat Unit Nat
  | 0, _, _ => ret 1
  | n+1, _, outer =>
    enter arity (fun _ => 0)
      (fun _ saved _ => bind (saved ()) fun x => bind (saved ()) fun y => ret (x + y))
      (n+5) (fun _ : Unit => outer n ())
example : enter arity (fun _ => 0) nested 3 () = ret 8 := by decide +kernel

-- A closure forces its saved predecessor only after the creating helper returns.
private def escaped : Step Nat Unit (Unit → Run Nat)
  | 0, _, _ => ret (fun _ => ret 1)
  | n+1, _, cb => ret fun _ => bind (cb n ()) fun k => bind (k ()) fun x => ret (x+1)
example : bind (enter arity (fun _ _ => ret 0) escaped 4 ()) (fun k => k ()) =
    ret 5 := by decide +kernel

end Checks

def main : IO Unit := pure ()
