import KioSurface.Editor
import KioSurface.EditorShared

open Kio.Editor.Completion Kio.Editor.Completion.Shape

namespace EditorExamples

-- A finite cross-language check of the production type evidence. Product
-- is tag 0. Nominal identities and arity remain part of each shape.
def shapes : List Shape := [
  hole, atom 1, atom 2, atom 3, atom 4,
  join 0 (atom 1) (atom 2), join 0 (atom 3) (join 0 (atom 1) (atom 2)),
  join 1 (atom 1) (atom 2), join 2 (atom 1) (atom 2),
  join 0 hole (atom 2), join 3 (atom 3) (atom 1), join 3 (atom 3) hole,
  join 4 (atom 1) (atom 1)]

def choices := [Candidate.unknown, .value] ++ shapes.map Candidate.function ++
  [.function (join 0 (atom 1) (atom 2))]

def arguments (first : Bool) (r : Shape) : List (Option Shape) := [
  none, some r, some (if first then join 0 r (atom 1) else join 0 (atom 1) r),
  some (if first then join 0 r (join 0 (atom 1) (atom 2))
    else join 0 (atom 1) (join 0 (atom 2) r))]

def table : List String :=
  shapes.zipIdx.flatMap fun (r, i) =>
  choices.zipIdx.flatMap fun (c, j) =>
  [true, false].flatMap fun first =>
  (arguments first r).zipIdx.map fun (packet, k) =>
  s!"{i} {j} {first} {k} {offer first r packet c}\n"

end EditorExamples

#print axioms Kio.Editor.exact_references
#print axioms Kio.Editor.definition_agrees
#print axioms Kio.Editor.preserves_iff
#print axioms Kio.Editor.all_bindings
#print axioms Kio.Editor.group_bindings
#print axioms Kio.Editor.Ranges.same_span
#print axioms Kio.Editor.Ranges.preserves_text
#print axioms Kio.Editor.Completion.common
#print axioms Kio.Editor.Completion.ordinary_eligible
#print axioms Kio.Editor.Completion.exact_when_known
#print axioms Kio.Editor.Completion.lexical
#print axioms Kio.Editor.Completion.in_scope
#print axioms Kio.Editor.Completion.first_position
#print axioms Kio.Editor.Completion.last_position
#print axioms Kio.Editor.Completion.function_eligible
#print axioms Kio.Editor.Completion.packet_eligible
#print axioms Kio.Editor.Rewrite.chain
#print axioms Kio.Editor.Completion.Shared.solve_iff
#print axioms Kio.Editor.Completion.Shared.order
#print axioms Kio.Editor.Completion.Shared.compatible
#print axioms Kio.Editor.Completion.Shared.anchored
#print axioms Kio.Editor.Completion.Shared.project
#print axioms Kio.Editor.Completion.Shared.keep
#print axioms Kio.Editor.Completion.Shared.eligible_iff
#print axioms Kio.Editor.Completion.Shared.across

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected editor comparison path")
  IO.FS.writeFile file (String.join EditorExamples.table)
