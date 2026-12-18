import KioSurface.BackendBounded

open Kio.Backend.Bounded

#print axioms recover
#print axioms fits
#print axioms folded
#print axioms assigned
#print axioms Kio.Backend.Bounded.enumerate
#print axioms assignedCompact

private def compactRows (stream : IO.FS.Handle) : IO Unit := do
  let initials := "ABCDEFGHIJKLMNOPQRSTUVWXYZ_$".toList
  let rest := "abcdefghijklmnopqrstuvwxyz0123456789_$".toList
  for bits in [32, 64] do
    let cap := 2 ^ bits - 1
    for limit in [:22] do
      -- A full-width stem reaches the numbered suffix immediately.
      let start := 10 ^ (limit - 2) - 1
      if start < cap then
        let last := cap - start - 1
        let boundaries := (List.range (limit+1)).flatMap fun n =>
          [before n - 1, before n, before n + 1]
        for i in ([0, 1, 26, 27, 28, 37, 38, last] ++ boundaries).eraseDups do
          if i ≤ last then
            let key := match compact cap limit 0 i with
              | none => "!"
              | some (first, ds) =>
                String.ofList (initials[first]! :: ds.reverse.map (fun d => rest[d]!))
            stream.putStrLn s!"compact {bits} {limit} {start+i} {key}"

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected bounded names table")
  IO.FS.withFile file .write fun stream => do
    compactRows stream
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
