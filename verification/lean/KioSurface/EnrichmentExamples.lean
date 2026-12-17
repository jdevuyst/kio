import KioSurface.Enrichment

open Kio.Enrichment

#print axioms interval
#print axioms joined
#print axioms complete
#print axioms reuse

namespace EnrichmentExamples

-- Include the exact upper bound as an adversarial catalogue entry.
def paths : List Path :=
  [[], [97], [97,0], [97,0,97], [97,47,97], [97,97], [98], [195,169]]

def heads : List Head := [[], [[65]], [[97],[65]]]

def names := paths.flatMap fun owner => heads.map fun head => (owner, head)

def table (mask salt : Nat) : Table Nat :=
  names.zipIdx.filterMap fun (name, i) =>
    if mask.testBit ((i + salt) % 8) then some (name, i + 1) else none

def facts (mask : Nat) : Facts Nat Nat Nat :=
  ⟨paths.zipIdx.filter fun (_, i) => mask.testBit i, table mask 0, table mask 3⟩

def ids (rows : Table Nat) := String.intercalate "," (rows.map fun x => toString x.2)

end EnrichmentExamples

open EnrichmentExamples

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected enrichment table")
  IO.FS.withFile file .write fun stream => do
    for mask in [:256] do
      for (path, i) in paths.zipIdx do
        let (purity, fields, members) := scope path (facts mask)
        stream.putStrLn s!"{mask} {i} {purity.getD 8} {ids fields} {ids members}"
