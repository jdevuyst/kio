import KioSurface.Propagation

open Kio.Backend.Propagation

#print axioms fixed
#print axioms decreases
#print axioms reachable
#print axioms same

private def bit (mask : Nat) : Facts := ⟨fun i => mask.testBit i⟩

private def encode (n : Nat) (result : Facts) : Nat :=
  (List.range n).foldl (fun x i => if result i then x + 2^i else x) 0

private def outcome (v : View) (n : Nat) (g : Graph) (s : Nat) :=
  (close v g (bit s)).map (encode n)

private def cycle : Graph := [(0,[1]), (1,[0,2]), (2,[]), (3,[3])]
example : outcome .live 4 cycle 0 = some 0 := by decide
example : outcome .snapshot 4 cycle 4 = some 7 := by decide
example : outcome .live 4 cycle.reverse 1 = some 3 := by decide

private def writeGraph (out : IO.FS.Handle) (n graph seed : Nat) : IO Unit := do
  let nodes := List.range n
  let rows := nodes.map fun i => (i, nodes.filter fun j => graph.testBit (n*i+j))
  let some result := outcome .live n rows seed | throw (IO.userError "fuel exhausted")
  unless outcome .snapshot n rows.reverse seed == some result do
    throw (IO.userError "different closures")
  out.putStrLn s!"{n} {graph} {seed} {result}"

def main (args : List String) : IO Unit := do
  let [path] := args | throw (IO.userError "expected output file")
  IO.FS.withFile path .write fun out => do
    for graph in [:512] do
      for seed in [:8] do writeGraph out 3 graph seed
    for n in [4:9] do
      let chain := (List.range (n-1)).foldl (fun x i => x + 2^(n*i+i+1)) 0
      writeGraph out n chain (2^(n-1))
      writeGraph out n (chain + 2^(n*(n-1))) 1
