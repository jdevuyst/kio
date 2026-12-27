import KioSurface.Selecting

open Kio.Surface.Ordinary.Selecting

#print axioms independent
#print axioms distinguish
#print axioms exact
#print axioms header
#print axioms eligible
#print axioms unresolved
#print axioms rigid
#print axioms retry

namespace SelectingExamples

def views : List (Option View) :=
  [none, some .unit, some (.goal 0), some (.infer 0),
   some (.all .star (.pair .arrow (.bound 0) (.bound 0))),
   some (.all .star (.pair .arrow (.goal 0) .unit)),
   some (.all .star (.pair .arrow .unit (.infer 0))),
   some (.all .star (.pair .product .unit (.goal 1))),
   some (.all .star (.pair .sum (.infer 1) .bottom)),
   some (.all .star (.pair .apply (.atom 0) (.goal 1))),
   some (.all .star (.all .star (.pair .apply (.atom 0) (.infer 1)))),
   some (.all .star (.pair .arrow (.goal 2) (.goal 2))),
   some (.all .star (.all .star (.pair .arrow (.bound 1) (.bound 0)))),
   some (.pair .arrow .unit .unit),
   some (.all .star (.pair .product (.infer 1) (.goal 2))),
   some (.all .star (.pair .sum .unit .bottom)),
   some (.pair .product .unit (.all .star (.pair .arrow (.bound 0) (.bound 0)))),
   some (.pair .product (.goal 0) (.all .star (.pair .arrow (.bound 0) (.bound 0)))),
   some (.pair .arrow (.all .star (.pair .arrow (.bound 0) (.bound 0))) (.infer 0)),
   some (.pair .apply (.atom 0) (.all .star (.pair .arrow (.bound 0) (.bound 0))))]

def sample (n : Nat) : State :=
  ⟨n % 2, n.testBit 1, n.testBit 2, !n.testBit 3, n.testBit 4,
    if n.testBit 5 then 2 else 0,
    (List.replicate ((n / 64) % 4) true) ++ (if n.testBit 8 then [false] else []),
    if n.testBit 9 then 1 else 3⟩

end SelectingExamples

open SelectingExamples

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected decisions file")
  IO.FS.withFile file .write fun stream => do
    for n in [:1024] do
      for (h, i) in [Head.goal, .forallType, .other].zipIdx do
        let row := views.map fun v => if offer (sample n) h v then "1" else "0"
        stream.putStrLn s!"{n} {i} {String.join row}"
