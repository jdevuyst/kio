import KioPrime.CompatibleReduction
import KioPrime.Render

open Kio.Prime Kio.Prime.Examples

#print axioms Kio.Prime.HasType.weakenType
#print axioms Kio.Prime.HasType.substituteValues
#print axioms Kio.Prime.ValueHeadStep.preserves
#print axioms Kio.Prime.HasType.substituteType
#print axioms Kio.Prime.TypeHeadStep.preserves
#print axioms Kio.Prime.CompatibleStep.preserves
#print axioms Kio.Prime.HasType.progress

namespace HeadReductionExamples

private abbrev arrow := Ty.binary .arrow
private def identity (index : Nat) : Term := .lam (.bound index) (.var 0)
private def underTypeBinder : Term := .tlam .star (.var 0)
private def capturedType : Term := .tlam .star (identity 0)
private def retainedType : Term := .tlam .star (identity 1)
private def typeResult : Ty := .all .star (arrow (.bound 1) (.bound 1))
private def retainedValue : Term := .lam .unit (.var 1)
private def capturedValue : Term := .lam .unit (.var 0)
private def valueResult : Ty := arrow .unit (.bound 0)
private def typeLet : Term := .letE (identity 0) underTypeBinder
private def typeBeta : Term := .app (.lam (arrow (.bound 0) (.bound 0)) underTypeBinder) (identity 0)
private def valueLet : Term := .letE (.var 0) retainedValue

example : ValueHeadStep typeLet retainedType := .letE
example : ValueHeadStep typeBeta retainedType := .beta
example : ValueHeadStep valueLet retainedValue := .letE

private def writeCase (dir : System.FilePath) (name : String) (term : Term) (expected : Ty)
    (accepted : Bool) : IO Unit := do
  let names := ["payload"]
  let ctx := [Ty.bound 0]
  unless (infer (fun _ => none) [.star] ctx term == some expected) == accepted do
    throw (IO.userError s!"unexpected modeled verdict for {name}")
  let out := dir / name
  IO.FS.createDirAll (out / "src")
  IO.FS.writeFile (out / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
  IO.FS.writeFile (out / "src" / "api.kio") ("mod api;\npub fn witness[X](payload: X) -> " ++
    Source.typeIn ["X"] expected ++ " { " ++ blockText names term ["X"] ++ " }\n")
  IO.FS.writeFile (out / "expected.exit") (if accepted then "0\n" else "14\n")
  unless accepted do
    IO.FS.writeFile (out / "expected.diagnostic") "type mismatch\n"

-- This body contains a second live type application. Instantiating its
-- argument with Unit tests substitution at a written argument as well as
-- capture avoidance when the caller supplies its outer type variable.
private def nestedTypeApp (arg : Ty) : Term := .tapp (.tlam .star (identity 0)) arg
private def abstractedTypeApp : Term := .tlam .star (nestedTypeApp (.bound 1))
private def typeRedex (arg : Ty) : Term := .tapp (.tlam .star abstractedTypeApp) arg
private def typeContractum (arg : Ty) : Term := .tlam .star (nestedTypeApp arg)
private def unitResult : Ty := .all .star (arrow .unit .unit)

example : TypeHeadStep (typeRedex (.bound 0)) (typeContractum (.bound 1)) := .beta
example : TypeHeadStep (typeRedex .unit) (typeContractum .unit) := .beta

example :
    let reduct := Term.tlam .star (.lam (.bound 0) (.var 0))
    HasType (fun _ => none) [] [] reduct (.all .star (arrow (.bound 0) (.bound 0))) := by
  have step : CompatibleStep
      (.tlam .star (.lam (.bound 0) (.letE .unit (.var 1))))
      (.tlam .star (.lam (.bound 0) (.var 0))) := .tlamBody (.lamBody (.valueHead .letE))
  exact step.preserves (infer_sound _ rfl)

example :
    let redex := Term.tapp (.tlam .star (.lam (.bound 0) (.var 0))) .unit
    ∃ reduct, CompatibleStep redex reduct := by
  have typed : HasType (fun _ => none) [] []
      (.tapp (.tlam .star (.lam (.bound 0) (.var 0))) .unit) (arrow .unit .unit) :=
    infer_sound _ rfl
  rcases typed.progress rfl with value | step
  · cases value
  · exact step

example :
    let value := Term.lam .unit (.letE .unit (.var 1))
    PureValue value ∧ CompatibleStep value (.lam .unit (.var 0)) :=
  ⟨.lam, .lamBody (.valueHead .letE)⟩

def write (dir : System.FilePath) : IO Unit := do
  writeCase dir "value-reduction-type-let" typeLet typeResult true
  writeCase dir "value-reduction-type-beta" typeBeta typeResult true
  writeCase dir "value-reduction-type-retained" retainedType typeResult true
  writeCase dir "value-reduction-type-captured" capturedType typeResult false
  writeCase dir "value-reduction-value-let" valueLet valueResult true
  writeCase dir "value-reduction-value-retained" retainedValue valueResult true
  writeCase dir "value-reduction-value-captured" capturedValue valueResult false
  writeCase dir "type-reduction-ambient-redex" (typeRedex (.bound 0)) typeResult true
  writeCase dir "type-reduction-ambient-contractum" (typeContractum (.bound 1)) typeResult true
  writeCase dir "type-reduction-ambient-captured" (typeContractum (.bound 0)) typeResult false
  writeCase dir "type-reduction-unit-redex" (typeRedex .unit) unitResult true
  writeCase dir "type-reduction-unit-contractum" (typeContractum .unit) unitResult true
  writeCase dir "type-reduction-unit-stale-argument" (typeContractum (.bound 1)) unitResult false

end HeadReductionExamples

def main (args : List String) : IO UInt32 := do
  let [path] := args | throw (IO.userError "expected case directory")
  HeadReductionExamples.write path
  return 0
