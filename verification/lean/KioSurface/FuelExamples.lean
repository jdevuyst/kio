import KioSurface.Fuel

open Kio.StructuralRecursion Kio.StructuralRecursion.Fuel

#print axioms stack_correct
#print axioms measured
#print axioms exact_entry
#print axioms accepts

private def leaves (max : Nat) : List (String × Value) :=
  [("unit", .scalar), ("bool", .scalar), ("int", .scalar), ("float", .scalar),
   ("str", .scalar), ("term", .scalar), ("diagnostic", .scalar),
   ("var", .scalar), ("name", .scalar), ("zero", .arity 0), ("arity", .arity 4),
   ("largest", .arity (max - 1)), ("overflow", .arity max),
   ("neutral", .reflected .neutral), ("closed", .reflected (.branch [.atom 1, .atom 1])),
   ("hole", .projected .hole), ("goal", .projected .hole),
   ("open", .projected (.branch [.atom 1, .hole])),
   ("forall", .projected (.branch [.branch [.atom 1, .atom 1]])),
   ("sum", .projected (.branch [.atom 1, .atom 1])),
   ("path", .projected (.branch [.atom 1, .hole, .atom 1])),
   ("recipe", .scalar), ("callback", .blocked), ("incomplete", .blocked),
   ("fills", .blocked), ("identity", .blocked), ("closure", .blocked),
   ("primitive", .blocked), ("newtype", .blocked), ("atom", .blocked),
   ("case", .blocked), ("seq", .blocked), ("stuck", .blocked), ("stuckTy", .blocked)]

private def render : Option Nat → String
  | some n => toString n
  | none => "-"

private def row (m : Measures Value) (label : String) (v : Value) : String :=
  let edges := [(3, 3), (2, 4), (4, 2), (6, 6)]
  let results := edges.map fun (root, current) =>
    ((edge m root current v).toOption.map Subtype.val)
  String.intercalate " " (label :: ((m.initial v :: m.recursive v :: results).map render))

def main (args : List String) : IO Unit := do
  let [out] := args | throw (IO.userError "expected the measurement table path")
  let max := USize.size - 1
  let m := valueMeasures max
  let seeds := leaves max
  IO.FS.withFile out .write fun file => do
    for (label, v) in seeds do
      file.putStrLn (row m label v)
      file.putStrLn (row m (label ++ "/") (.data [v]))
      for (other, w) in seeds do
        file.putStrLn (row m (label ++ "/" ++ other) (.data [v, w]))
