import KioSurface.BackendBranches

open Kio.Backend.Branches

#print axioms label
#print axioms nested_body
#print axioms position
#print axioms sound

namespace BranchExamples

def binding (s : String) : Option Binding := do
  let [p, x] := s.splitOn "," | none
  return ⟨← p.toNat?, ← x.toNat?⟩

def row (s : String) : Option Row := do
  let [i, p, x] := s.splitOn "," | none
  return ⟨← i.toNat?, ⟨← p.toNat?, ← x.toNat?⟩⟩

def parse (host : String) (pieces : List String) : Option Program := do
  match host with
  | "go" | "js" | "ts" | "rs" | "rust" | "rust-shared" | "sw" | "swift" =>
    let bound :: rest := pieces | none
    return .table (← bound.toNat?) (← rest.mapM row)
  | "wire" | "java" | "python" => return .vector (← pieces.mapM binding)
  | "hs" | "rank" | "haskell" =>
    let last :: rest := (← pieces.mapM binding).reverse | none
    return .binary rest.reverse last
  | _ => none

def check (n : Nat) (lang line : String) (rotate : Bool := false) : Bool := Id.run do
  let count :: host :: pieces := line.splitOn " " | return false
  if count.toNat? != some n || host != lang then return false
  let some p := parse host pieces | return false
  let slot := fun i => Binding.mk i (if rotate then i % n + 1 else i)
  let arms := (List.range (n - 1)).map fun i => slot (i+1)
  return accepts arms (slot n) p

#guard check 2 "js" "2 js 2 0,1,1 1,2,2" == true
#guard check 2 "rs" "2 rs 2 1,1,1 0,2,2" == false
#guard check 2 "hs" "2 hs 1,1 1,2" == false
#guard check 2 "wire" "2 wire 1,2 2,1" == false

end BranchExamples

def main (args : List String) : IO Unit := do
  if args == ["--model-only"] then return
  let [path] := args | throw (IO.userError "expected renderer observations")
  let lines ← IO.FS.lines path
  let mut pos := 0
  for n in [2:34] do
    for lang in ["js", "go", "rs", "sw", "hs", "rank", "wire"] do
      let some line := lines[pos]? | throw (IO.userError s!"missing {lang} match of arity {n}")
      unless BranchExamples.check n lang line do
        throw (IO.userError s!"wrong {lang} branch selection at arity {n} in {line}")
      pos := pos + 1
  for n in [2, 3, 5, 11, 17] do
    for rotate in [false, true] do
      for host in ["js", "ts", "python", "java", "go", "rust", "rust-shared", "swift", "haskell"] do
        let some row := lines[pos]? | throw (IO.userError s!"missing {host} package of arity {n}")
        unless BranchExamples.check n host row rotate && !BranchExamples.check n host row (!rotate) do
          throw (IO.userError s!"wrong {host} callback at arity {n} in {row}")
        pos := pos + 1
  unless pos == lines.size do throw (IO.userError "unexpected extra dispatch")
