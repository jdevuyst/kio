import KioSurface.Admission

open Kio.Admission

#print axioms claim_at
#print axioms protects_inputs
#print axioms separate
#print axioms first_write
#print axioms current_owner
#print axioms retry_check
#print axioms same_admission
#print axioms excludes_inputs

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected admission table")
  let plan : Plan := ⟨[3], fun _ => false, fun n => if n = 3 then some 0 else none,
                       [1, 2], fun _ => [1]⟩
  let entries : List (String × Entry) :=
    [("missing", .missing), ("empty", .empty), ("matching", .marked 5),
     ("wrong", .marked 6), ("unmarked", .foreign)]
  IO.FS.withFile file .write fun stream => do
    for (name, entry) in entries do
      for mode in [Attempt.miss, .hit] do
        let actions := dispatch plan 0 3 5 entry entry mode
        let result := if actions.contains .copy then "restore"
          else if actions.contains .emit then "emit" else "reject"
        stream.putStrLn s!"{name} {if mode == .hit then 1 else 0} {result}"
