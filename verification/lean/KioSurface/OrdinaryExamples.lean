import KioSurface.ReturnedStage
import KioPrime.Render

open Kio.Prime Kio.Surface Kio.Surface.Ordinary Kio.Prime.Examples

namespace OrdinaryCases

private def unary := Ty.binary .arrow .unit .unit
private def product (a b : Ty) := Ty.binary .product a b
private def scheme (a b : Ty) := Ty.all .star (.binary .arrow a b)
private def ctx := [unary, scheme (.bound 0) (.bound 0),
  scheme (.bound 0) (product (.bound 0) (.bound 0)),
  scheme (product (.bound 0) (.bound 0)) (.bound 0), scheme .unit (.bound 0),
  scheme (.binary .arrow .unit (.bound 0)) (.bound 0), unary]
private def names := ["action", "keep", "twice", "pick", "make", "invoke", "step"]
private def explicit (t : Term) := Expr.body (.explicit t)
private def bare := Expr.body (.lambda (.explicit (.var 0)))
private def use (f : Nat) (x : Expr) := Expr.call (.var f) none x
private def act := Term.app (.var 0) .unit
private def alias := explicit (.var 0)

structure Sample where
  name : String
  target : Ty
  expr : Expr
  code : Nat

private def callbackType := scheme (.binary .arrow .unit (.bound 0)) (.bound 0)
private def marked (program : Program) (body : Expr) :=
  Expr.callback (.marked callbackType program) none body
private def invoke := Program.give .invoke
private def anchor := Program.relate (.fixed unary) invoke
private def observe := Program.relate (.fixed unary) (.inspect invoke invoke)
private def scalarLet (rhs : Expr) := Expr.letE none rhs alias
private def checkedCall := use 2 bare  -- under the Unit callback binder
private def ordinaryCallback (body : Expr) := Expr.callback (.function (.var 5)) none body

private def identityAt (i : Nat) := Ty.binary .arrow (.bound i) (.bound i)

private def samples : List Sample := [
  ⟨"operand", .unit, .letE none (use 1 (explicit act)) alias, 0⟩,
  ⟨"context", unary, use 1 bare, 0⟩,
  ⟨"let-boundary", unary, .letE none (use 1 bare) alias, 14⟩,
  ⟨"typed-let", unary, .letE (some unary) (use 1 bare) alias, 0⟩,
  ⟨"nested", unary, use 1 (use 1 bare), 0⟩,
  ⟨"result-product", product unary unary, use 2 bare, 0⟩,
  ⟨"output-conflict", product .unit unary, use 2 (explicit .unit), 14⟩,
  ⟨"input-product", .unit, .letE none (use 3 (explicit (.pair act .unit))) alias, 0⟩,
  ⟨"input-conflict", .unit, .letE none (use 3 (explicit (.pair act (.lam .unit .unit)))) alias, 14⟩,
  ⟨"written", .unit, .letE none (.call (.var 1) (some unary) bare)
    (explicit (.app (.var 0) (.app (.var 1) .unit))), 0⟩,
  ⟨"result-only", unary, use 4 (explicit .unit), 0⟩,
  ⟨"no-anchor", unary, .letE none (use 4 (explicit .unit)) alias, 14⟩,
  ⟨"inferred-let", .unit, .letE none (use 1 (explicit (.var 0)))
    (explicit (.app (.var 0) .unit)), 0⟩,
  ⟨"nested-chain", .unit, use 1 (use 3 (explicit (.pair act .unit))), 0⟩,
  ⟨"macro-in-call", unary, scalarLet (use 1 (marked anchor bare)), 0⟩,
  ⟨"call-in-macro", unary, scalarLet (marked anchor checkedCall), 0⟩,
  ⟨"callback-let", unary, scalarLet (marked anchor (scalarLet checkedCall)), 14⟩,
  ⟨"callback-typed-let", unary, scalarLet (marked anchor (.letE (some unary) checkedCall alias)), 0⟩,
  ⟨"missing-relation", unary, scalarLet (use 1 (marked invoke bare)), 14⟩,
  ⟨"strict", unary, scalarLet (use 1 (marked observe bare)), 15⟩,
  ⟨"written-strict", unary, .call (.var 1) (some unary) (marked observe bare), 0⟩,
  ⟨"product-strict", product unary unary, use 2 (marked observe bare), 0⟩,
  ⟨"whole-poly", scheme (.bound 0) (.bound 0),
    use 1 (marked (.inspect invoke invoke) (explicit (.tlam .star (.lam (.bound 0) (.var 0))))), 0⟩,
  ⟨"whole-poly-let", scheme (.bound 0) (.bound 0),
    scalarLet (use 1 (marked (.inspect invoke invoke) (explicit (.tlam .star (.lam (.bound 0) (.var 0)))))), 0⟩,
  ⟨"ordinary-unknown", unary, scalarLet (ordinaryCallback checkedCall), 14⟩,
  ⟨"ordinary-known", unary, ordinaryCallback checkedCall, 0⟩,
  ⟨"mixed-effect", .unit, scalarLet (marked (.relate (.fixed .unit) invoke)
      (use 2 (explicit (.app (.var 1) (.app (.var 7) .unit))))), 0⟩,
  ⟨"abstract-expected", .all .star (identityAt 0), .typeLambda .star none bare, 0⟩,
  ⟨"abstract-written", .all .star (identityAt 0), scalarLet (.typeLambda .star (some (identityAt 0)) bare), 0⟩,
  ⟨"abstract-missing", .all .star (identityAt 0), scalarLet (.typeLambda .star none bare), 14⟩,
  ⟨"abstract-nested", .all .star (.all .star (identityAt 1)),
    .typeLambda .star none (.typeLambda .star none bare), 0⟩,
  ⟨"abstract-kind", .all .star .unit, .typeLambda (.constructor .star) none (explicit .unit), 14⟩,
  ⟨"abstract-annotation", .all .star .unit, .typeLambda .star (some unary) bare, 14⟩,
  ⟨"abstract-incomplete", .unit, .letE none (.typeLambda (.constructor .star) none
    (.typeLambda .star none (explicit .unit))) (explicit .unit), 14⟩,
  ⟨"abstract-scheme", .all (.constructor .star) (.all .star (identityAt 0)),
    .typeLambda (.constructor .star) none (.typeLambda .star none bare), 0⟩
]

private def captured : Sample := ⟨"abstract-capture", .all .star (.bound 1),
  scalarLet (.typeLambda .star none (explicit (.var 7))), 0⟩

private def result (s : Sample) (captures : Bool := false) :=
  let ks := if captures then [.star] else []
  let bindings := if captures then ctx ++ [.bound 0] else ctx
  Ordinary.elaborate (fun _ => none) ks bindings (some s.target) s.expr

private def code : Except Failure α → Nat
  | .ok _ => 0
  | .error .typing => 14
  | .error .observation => 15

private def allCases := samples.map (fun s => (s, false)) ++ [(captured, true)]

example : allCases.all (fun (s, captures) => code (result s captures) == s.code) := by decide

-- The model propagates the monomorphic result immediately. For this one bare
-- result variable the compiler can run the nested observation before doing so.
example : (result ⟨"inferred-strict", unary, use 1 (marked observe bare), 0⟩).isOk := by decide

example : resultHasNoReturnedForall (.product (.slot 0) (.slot 0)) none = true := rfl
example : resultHasNoReturnedForall (.slot 0) (some unary) = true := rfl
example : resultHasNoReturnedForall (.slot 0)
    (some (.all .star (identityAt 0))) = false := rfl

-- A supplied complete universal is valid. An unbound variable and a
-- higher-kinded universal with a non-function body still fail at the header.
example : checkedHeader (fun _ => none) [] [callbackType] = some (some callbackType) := rfl
example : checkedHeader (fun _ => none) [] [.bound 0] = none := rfl
example : checkedHeader (fun _ => none) [] [.all (.constructor .star) .unit] = none := rfl

def write (path : String) : IO Unit := do
  IO.FS.writeFile path (String.join (allCases.map fun (s, captures) =>
    let verdict := result s captures
    let scope := if captures then ["Outer"] else []
    let context := if captures then names ++ ["value"] else names
    let body := match verdict with
      | .error _ => ""
      | .ok (q, _) => blockText context q scope
    s!"{s.name}\t{code verdict}\t{Source.typeIn scope s.target}\t{body}\n"))

private def poly := scheme (.bound 0) (.bound 0)
private def stageContext := [scheme (.bound 0) (.bound 0), Ty.binary .arrow .unit poly]
private def stageAtoms : AtomKinds := fun _ => none

-- The strict callback has a written expectation. Its preselected operand
-- may contain a type application, independently of the final result stage.
private def stageCall (written : Ty) (supply : Term) : Expr :=
  .call (.var 0) (some written) (marked (.inspect invoke invoke) (explicit supply))

private def stageResult (written : Ty) (supply : Term) : Option (Term × Ty) := do
  let (completed, seen) ← (Ordinary.elaborate stageAtoms [] stageContext none
    (stageCall written supply)).toOption
  finishReturned stageAtoms [] completed seen (some unary)

private def supply := Term.app (.var 2) .unit
private def applyKeep (written : Ty) (operand : Term) : Term :=
  .app (.tapp (.var 0) written) (.app (.lam .unit operand) .unit)

example : stageResult unary (.tapp supply .unit) =
    some (applyKeep unary (.tapp supply .unit), unary) := rfl
example : stageResult poly supply =
    some (.tapp (applyKeep poly supply) .unit, unary) := rfl
example : finishReturned stageAtoms [] (applyKeep poly supply) poly none =
    some (applyKeep poly supply, poly) := rfl
example : finishReturned stageAtoms [] (applyKeep poly supply) poly (some poly) =
    some (applyKeep poly supply, poly) := rfl
example : finishReturned stageAtoms [] (.var 0) (.all .star .unit) (some .unit) = none := rfl
example : finishReturned stageAtoms [] (.var 0) poly
    (some (.binary .arrow .unit .bottom)) = none := rfl

def writeReturned (path : String) : IO Unit := do
  let some (monoTerm, _) := stageResult unary (.tapp supply .unit) |
    throw (IO.userError "missing exact monotype case")
  let some (polyTerm, _) := stageResult poly supply |
    throw (IO.userError "missing returned universal case")
  IO.FS.writeFile path (String.join ([ ("strict-mono", monoTerm), ("strict-poly", polyTerm) ].map
    fun (name, term) => s!"{name}\t{blockText ["keep", "supply"] term}\n"))


end OrdinaryCases

#print axioms Kio.Surface.Ordinary.selects_iff
#print axioms Kio.Surface.Ordinary.resultHasNoReturnedForall_iff
#print axioms Kio.Surface.Ordinary.resolvedResultHasNoReturnedForall_iff
#print axioms Kio.Surface.Ordinary.missing_header
#print axioms Kio.Surface.Ordinary.elab_iff
#print axioms Kio.Surface.Ordinary.Elaborates.prime
#print axioms Kio.Surface.Ordinary.Elaborates.whole_result
#print axioms Kio.Surface.Ordinary.supportedArgument_iff
#print axioms Kio.Surface.Ordinary.returnedEquations_exact
#print axioms Kio.Surface.Ordinary.Elaborates.finish_value_call

def main (args : List String) : IO Unit := do
  let [out, returned] := args | throw (IO.userError "expected sample table paths")
  OrdinaryCases.write out
  OrdinaryCases.writeReturned returned
