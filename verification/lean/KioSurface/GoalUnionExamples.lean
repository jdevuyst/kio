import KioSurface.GoalUnion

open Kio.Surface.GoalUnion

#print axioms oriented
#print axioms valid
#print axioms combine
#print axioms equation
#print axioms exactSolutions
#print axioms permutation
#print axioms restore
#print axioms transaction

private def pair (n : Nat) : Edge := (n % 4, (n / 4) % 4)

def main (args : List String) : IO Unit := do
  let [table] := args | throw (IO.userError "expected goal table")
  IO.FS.withFile table .write fun stream => do
    for word in [:4096] do
      let es := [pair word, pair (word / 16), pair (word / 256)]
      for m in [:16] do
        let s := solve (start m.testBit) es
        let result := (List.range 4).map fun i =>
          toString (s.root i + if s.mono (s.root i) then 4 else 0)
        stream.putStrLn s!"{word} {m} {String.join result}"
