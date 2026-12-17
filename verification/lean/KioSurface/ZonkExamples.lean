import KioSurface.GoalWork
import KioSurface.GoalCommits
import KioSurface.Zonk

open Kio.Surface.Ordinary.Selecting
open Kio.Surface.Ordinary.Selecting.Zonk

#print axioms GoalWork.exactSolutions
#print axioms GoalWork.sameAnswer
#print axioms GoalWork.independent
#print axioms GoalWork.rejected
#print axioms GoalWork.exclusive

#print axioms stable
#print axioms unfoldSlot
#print axioms openOnly
#print axioms idempotent
#print axioms extendsFree
#print axioms preserves
#print axioms results
#print axioms universal
#print axioms GoalCommits.edge
#print axioms GoalCommits.usable
#print axioms GoalCommits.current
#print axioms GoalCommits.solution
#print axioms GoalCommits.all
#print axioms GoalCommits.witness
#print axioms GoalCommits.kept
#print axioms GoalCommits.equivalent
#print axioms GoalCommits.progress
#print axioms GoalCommits.restored
#print axioms GoalCommits.retry

private def encode : View → String
  | .goal i => s!"g{i}"
  | .infer i => s!"i{i}"
  | .bound i => s!"b{i}"
  | .atom i => s!"t{i}"
  | .unit => "u"
  | .bottom => "v"
  | .all _ v => "q" ++ encode v
  | .pair op a b =>
    let c := match op with
      | .arrow => "f"
      | .product => "p"
      | .sum => "s"
      | .apply => "a"
    c ++ encode a ++ encode b

private def binding (head code : Nat) : Snapshot
  | 0 => match head with
    | 0 => none
    | 1 => some (.atom 0)
    | _ => some (.pair .apply (.atom 1) .bottom)
  | i+1 =>
    if i ≥ 4 then none else
    let child := if i = 0 then View.unit else .goal i
    match (code / 7^i) % 7 with
    | 0 => none
    | 1 => some .bottom
    | 2 => some child
    | 3 => some (.pair .apply (.goal 0) child)
    | 4 => some (.pair .product child child)
    | 5 => some (.pair .sum .unit child)
    | _ => some (.pair .arrow child .unit)

def main (args : List String) : IO Unit := do
  let [table] := args | throw (IO.userError "expected type expansion table")
  IO.FS.withFile table .write fun stream => do
    for head in [:3] do
      for code in [:2401] do
        let s := binding head code
        let inputs := (List.range 5).map fun i => ((s i).map encode).getD "-"
        let t := View.all .star (.pair .arrow (.pair .apply (.goal 0) (.bound 0))
          (.pair .product (.goal 4) (.goal 3)))
        let root : View := .pair .product (.goal 4) (.pair .apply (.goal 0) (.goal 3))
        for input in [View.goal 4, root, t] do
          let result := rebuild (expand s id) input
          let known := (knownForall result).isSome
          stream.putStrLn s!"{String.intercalate " " inputs} {encode input} {encode result} {known}"
