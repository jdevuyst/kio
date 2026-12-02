import KioSurface.Annotation
import KioPrime.Source

open Kio.Surface.Annotation

namespace AnnotationCases

inductive Field where
  | closed | first | second | boundFirst | boundSecond
  deriving DecidableEq

private def fields := [Field.closed, .first, .second, .boundFirst, .boundSecond]
def rows := fields.flatMap (fun left => fields.map (left, ·))

theorem rows_complete (row : Field × Field) : row ∈ rows := by
  rcases row with ⟨l, r⟩
  cases l <;> cases r <;> decide

theorem rows_unique : rows.Nodup := by decide

private def name : Field → String
  | .closed => "closed"
  | .first => "first"
  | .second => "second"
  | .boundFirst => "bound-first"
  | .boundSecond => "bound-second"

private def field (outer : Nat) : Field → Tree Bool
  | .closed => .closed
  | .first => .slot false
  | .second => .slot true
  | .boundFirst => .binder outer (.binder (outer+1) (.binary (.slot false) .closed))
  | .boundSecond => .binder outer (.binder (outer+1) (.binary (.slot true) .closed))

/-- The caller writes Outer[_][_]. Its resolved alias forwards its two
    arguments to the inner template in reverse. -/
private def materialize (l r : Field) : Tree Nat :=
  plug (fun i => Tree.slot (if i then 0 else 1)) (.binary (field 0 l) (field 2 r))

/-- The admitted rows also identify observable field types by applying the
    alias to two distinct types, each different from the closed field. -/
private def concrete : Tree Nat → Option Kio.Prime.Ty
  | .closed => some .unit
  | .slot 0 => some (.binary .arrow .unit .unit)
  | .slot 1 => some (.binary .product .unit .unit)
  | .binary l r => return .binary .product (← concrete l) (← concrete r)
  | .slot _ | .binder .. => none

def write (file : String) : IO Unit := do
  let table := rows.map fun (l, r) =>
    let expanded := materialize l r
    let chosen := match diagnose [0, 1] expanded with
      | none => "ok"
      | some (source, binder) => s!"{source}:{binder}"
    let fieldType := (concrete expanded).map (Kio.Prime.Source.typeIn [])
    s!"{name l}\t{name r}\t{chosen}\t{fieldType.getD ""}\n"
  IO.FS.writeFile file (String.join table)

end AnnotationCases

#print axioms Kio.Surface.Annotation.routes_plug
#print axioms Kio.Surface.Annotation.diagnose_iff
#print axioms Kio.Surface.Annotation.admitted_iff
#print axioms AnnotationCases.rows_complete
#print axioms AnnotationCases.rows_unique

def main (args : List String) : IO Unit := do
  let [path] := args | throw (IO.userError "expected annotation-case table path")
  AnnotationCases.write path
