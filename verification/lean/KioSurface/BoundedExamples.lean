import KioSurface.BackendBounded

open Kio.Backend.Bounded

#print axioms recover
#print axioms fits
#print axioms folded
#print axioms assigned

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected bounded names table")
  IO.FS.withFile file .write fun stream => do
    let long := String.ofList (List.replicate 256 'A')
    for leaf in ["A", "Ab", "A_1", "A'9", "LongWord_12", long] do
      for sep in ['_', Char.ofNat 39] do
        for limit in List.range 15 ++ [244, 245, 254, 255] do
          for count in List.range 13 ++ [98, 99, 100, 101, 245, 255, 999, 1000, 999999, 1000000] do
            if count > 0 then
              let out := candidate leaf.toList limit sep (count - 1)
              let key := candidate leaf.toLower.toList limit sep (count - 1)
              let text := fun (xs : Option (List Char)) => (xs.map String.ofList).getD "!"
              stream.putStrLn s!"{leaf} {sep} {limit} {count} {text out} {text key}"
