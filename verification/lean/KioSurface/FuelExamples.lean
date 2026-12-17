import KioSurface.AliasArguments
import KioSurface.Fuel

open Kio.StructuralRecursion Kio.StructuralRecursion.Fuel

#print axioms stack_correct
#print axioms measured
#print axioms exact_entry
#print axioms accepts

open Kio.AliasArguments

#print axioms count_exact
#print axioms collect_exact
#print axioms finish_exact
#print axioms split_exact
#print axioms formal_order
#print axioms bind_exact

private def forestAt : Nat → List (Rope Nat)
  | 0 => [.leaf [], .leaf [1], .leaf [2, 3, 2]]
  | d + 1 =>
    let smaller := forestAt d
    forestAt 0 ++ smaller.flatMap fun x => smaller.map fun y => .concat x y

private def encode : Rope Nat → String
  | .leaf xs => "[" ++ String.intercalate "," (xs.map toString) ++ "]"
  | .concat a b => "+" ++ encode a ++ encode b

private def argumentCases (file : IO.FS.Handle) : IO Unit := do
  for r in forestAt 2 do
    for t in [r, formal r [4] (.leaf [5]), formal (.leaf [6]) [7] r] do
      let fields := encode t :: (collect [] [t]).map toString
      file.putStrLn (String.intercalate " " fields)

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
  let [out, ropes] := args | throw (IO.userError "expected measurement and argument table paths")
  IO.FS.withFile ropes .write argumentCases
  let max := USize.size - 1
  let m := valueMeasures max
  let seeds := leaves max
  IO.FS.withFile out .write fun file => do
    for (label, v) in seeds do
      file.putStrLn (row m label v)
      file.putStrLn (row m (label ++ "/") (.data [v]))
      for (other, w) in seeds do
        file.putStrLn (row m (label ++ "/" ++ other) (.data [v, w]))
