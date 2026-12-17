import KioSurface.Fold

open Kio.Fold Kio.StructuralRecursion

#print axioms cursor
#print axioms agrees
#print axioms order
#print axioms total

namespace FoldExamples

def sample (s : Nat) (item : Option Nat) : Run Nat :=
  let digit := item.getD 4
  some ⟨(s * 5 + digit) % 1009, if digit > 1 then some (.other (s + digit)) else none⟩

def words : Nat → List (List Nat)
  | 0 => [[]]
  | n+1 => (words n).flatMap fun xs => [0, 1, 2, 3].map (· :: xs)

def fault : Option Fault → String
  | none => "-"
  | some (.other n) => toString n
  | _ => "invalid"

def write (stream : IO.FS.Handle) (kind : String) (args : String) (items : Items Nat) : IO Unit := do
  for seen in [none, some (.other 99)] do
    let some reply := resume sample seen 7 items | throw (IO.userError "nonterminating fold")
    let trace := reply.calls.map fun (acc, x) => s!"{acc}.{x.getD 4}"
    let calls := String.intercalate "," ("start" :: trace)
    stream.putStrLn s!"{kind} {args} {fault seen} {calls} {reply.result} {fault reply.first}"

end FoldExamples

open FoldExamples

def main (args : List String) : IO Unit := do
  let [table] := args | throw (IO.userError "expected fold table path")
  IO.FS.withFile table .write fun stream => do
    for n in [:7] do
      for xs in words n do
        let digits := "v" ++ String.join (xs.map toString)
        write stream "values" digits (.values xs)
        write stream "prefix" digits (.values xs)
    for n in [:33] do
      write stream "count" (toString n) (.count n)
