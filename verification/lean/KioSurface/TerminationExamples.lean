import KioSurface.Loop
import KioSurface.StructuralPrograms

open Kio.StructuralRecursion

#print axioms Kio.Surface.Loop.one
#print axioms Kio.Surface.Loop.prefixSafe
#print axioms Kio.Surface.Loop.nesting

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

open Kio.Surface.Loop

-- Members 0 through 2 each choose a tail jump or save one pending
-- operation. Member 3 returns. Resumes have distinct labels 4 through 6.
private def program (mask : Nat) : Program Nat Nat Unit Nat where
  segment q := (q, if q ≥ 3 then .give ()
    else if mask.testBit q then .push (q+1) (4+q) else .jump (q+1))
  resume f _ := f

def main (args : List String) : IO Unit := do
  let [table] := args | throw (IO.userError "expected loop table path")
  IO.FS.withFile table .write fun out => do
    for mask in [:8] do
      for limit in [:8] do
        let (events, result) := observe (program mask) limit (.member 0 [])
        let expected := match result with
          | .inl _ => "expired"
          | .inr _ => String.intercalate "," (events.map toString)
        out.putStrLn s!"{mask} {limit} {expected}"
