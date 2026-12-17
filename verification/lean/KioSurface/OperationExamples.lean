import KioSurface.Operation

open Kio.Operation Kio.StructuralRecursion

#print axioms exact
#print axioms history
#print axioms isolation
#print axioms finish_root
#print axioms clean
#print axioms sufficient
#print axioms tight

namespace OperationExamples

def op (i : Nat) : Op :=
  match i with
  | 0 => .enter
  | 1 => .fault .initial
  | 2 => .fault .currentBound
  | 3 => .leave
  | _ => .drop

def code : Option Fault → String
  | none => "0"
  | some .initial => "1"
  | some .currentBound => "2"
  | _ => "!"

def sample (n : Nat) := (List.range 6).map fun i => op ((n / 5^i) % 5)

def row (n : Nat) : String :=
  let (s, results) := run advance ⟨0, none⟩ (sample n)
  s!"{String.join (results.map code)} {s.depth} {code s.first}"

end OperationExamples

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected fault table")
  IO.FS.withFile file .write fun stream => do
    for n in [:15625] do stream.putStrLn (OperationExamples.row n)
