import KioSurface.Extraction

open Kio.Fold.Extraction

#print axioms Kio.Fold.Extraction.order
#print axioms emptyStart
#print axioms completes

namespace ExtractionExamples

/-- Use different ids for a node, its child or variable, and each path
    argument. The path order deliberately disagrees with numerical order. -/
def views (n : Nat) : Nat → List (String × View)
  | 0 => [("u", .unknown), ("a", .atom n), ("e", .path n []),
          ("p", .path n [n+3, n+1, n+2])]
  | depth+1 =>
    (views (n+4) depth).flatMap fun (key, v) =>
      [("x" ++ key, .product n (n+1) v), ("s" ++ key, .sum n (n+1) v),
       ("b" ++ key, .binder n (n+1) v)]

def showBatch : Option Batch → String
  | none => "pending"
  | some b =>
    let suffix := b.remainder.map toString |>.getD "-"
    String.intercalate "," (b.items.map toString) ++ "/" ++ suffix

end ExtractionExamples

open ExtractionExamples

def main (args : List String) : IO Unit := do
  let [table] := args | throw (IO.userError "expected extraction table path")
  IO.FS.withFile table .write fun stream => do
    for n in [:6] do
      for (key, v) in views 1 n do
        let results := [Query.product, .sum, .binders, .arguments].map fun q =>
          showBatch (specification q v)
        stream.putStrLn (String.intercalate " " (key :: results))
