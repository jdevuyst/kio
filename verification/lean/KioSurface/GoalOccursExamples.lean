import KioSurface.GoalOccurs

open Kio.Surface.GoalOccurs

#print axioms path
#print axioms necessary
#print axioms sufficient
#print axioms safe

private def edges (word x : Nat) : List Nat :=
  (List.range x).filter fun i => word.testBit (x * (x-1) / 2 + i)

def main (args : List String) : IO Unit := do
  let [table] := args | throw (IO.userError "expected occurrence table")
  IO.FS.withFile table .write fun stream => do
    for word in [:1024] do
      for mask in [:32] do
        let roots := (List.range 5).filter mask.testBit
        let hits := (List.range 5).foldl (fun acc i =>
          if roots.any (search (edges word) i 4 []) then acc + 2^i else acc) 0
        stream.putStrLn s!"{word} {mask} {hits}"
