import KioSurface.Nested
import KioPrime.Render

open Kio.Prime Kio.Surface Kio.Surface.Ordinary Kio.Prime.Examples

namespace OrdinaryCases

private def unary := Ty.binary .arrow .unit .unit
private def product (a b : Ty) := Ty.binary .product a b
private def scheme (a b : Ty) := Ty.all .star (.binary .arrow a b)
private def poly := scheme (.bound 0) (.bound 0)
private def ctx := [unary, scheme (.bound 0) (.bound 0),
  scheme (.bound 0) (product (.bound 0) (.bound 0)),
  scheme (product (.bound 0) (.bound 0)) (.bound 0), scheme .unit (.bound 0),
  scheme (.binary .arrow .unit (.bound 0)) (.bound 0), unary,
  scheme (product (.bound 0) (.bound 0)) .unit, product poly poly,
  scheme (product .unit (.bound 0)) .unit, product .unit poly,
  scheme .unit (product (.bound 0) (.bound 0)), product poly unary]
private def names := ["action", "keep", "twice", "pick", "make", "invoke", "step",
  "take_pair", "both", "take_right", "right", "make_pair", "mixed"]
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
  ⟨"scheme-components", .unit, use 7 (explicit (.var 8)), 0⟩,
  ⟨"scheme-hole", .unit, use 7 (explicit (.var 8)), 0⟩,
  ⟨"scheme-written", .unit, .call (.var 7) (some poly) (explicit (.var 8)), 0⟩,
  ⟨"scheme-right", .unit, use 9 (explicit (.var 10)), 0⟩,
  ⟨"scheme-result", product poly poly, use 11 (explicit .unit), 0⟩,
  ⟨"scheme-conflict", .unit, use 7 (explicit (.var 12)), 14⟩,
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
  scalarLet (.typeLambda .star none (explicit (.var 13))), 0⟩

private def result (s : Sample) (captures : Bool := false) :=
  let ks := if captures then [.star] else []
  let bindings := if captures then ctx ++ [.bound 0] else ctx
  Ordinary.elaborate (fun _ => none) ks bindings (some s.target) s.expr

private def code : Except Failure α → Nat
  | .ok _ => 0
  | .error .typing => 14
  | .error .observation | .error .invalidResult => 15

example : Ordinary.elaborate (fun _ => none) [] ctx (some unary) (marked (.give .unit) bare) =
    .error .invalidResult := rfl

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

namespace Kio.Surface.Ordinary.SelectionControls
open Kio.Prime Kio.Surface.Equations

private def atoms : AtomKinds := fun _ => none
private def poly : Ty := .all .star (.binary .arrow (.bound 0) (.bound 0))
private def other : Ty := .all .star (.binary .arrow (.bound 0) .unit)
private def pair (t u : Ty) : Ty := .binary .product t u
private def slots := pair (.bound 0) (.bound 0)
private def scheme (d r : Ty) : Ty := .all .star (.binary .arrow d r)
private def run (d r actual : Ty) (written wanted : Option Ty) :=
  elaborate atoms [] [scheme d r, actual] wanted
    (.call (.var 0) written (.body (.explicit (.var 1))))

example : run slots .unit (pair poly poly) none none =
    .ok (.app (.tapp (.var 0) poly) (.var 1), .unit) := rfl

example : run .unit slots .unit none (some (pair poly poly)) =
    .ok (.app (.tapp (.var 0) poly) (.var 1), pair poly poly) := rfl

example : run slots .unit (pair poly other) none none = .error .typing := rfl
example : run .unit slots .unit none (some (pair poly other)) = .error .typing := rfl

-- A prior choice has an origin even for an incompatible operand.
-- The ordinary call rejects that operand when checking its domain.
private def fr : Frame := ⟨slots, .unit, .product (.slot 0) (.slot 0), .closed .unit⟩

example :
    CallFrame atoms [] [scheme slots .unit, pair poly other] (.var 0) fr ∧
    Selects (seedConstraints fr (some poly) none) (some poly) ∧
    Picks fr.domainShape (pair poly other) (some poly) poly ∧
    ¬ AllSlots slots (pair poly other) poly ∧
    run slots .unit (pair poly other) (some poly) none = .error .typing := by
  refine ⟨frame_iff.mp rfl, (selects_iff _ _).mp rfl, .prior, ?_, rfl⟩
  intro all
  have wrong : some other = some poly := all [.right] rfl
  cases wrong

-- Exact provenance alone cannot make a free de Bruijn index well scoped.
private def escaped : Ty := .all .star (.bound 1)
example : Supplied slots (pair escaped escaped) escaped ∧ ArgumentShape escaped ∧
    run slots .unit (pair escaped escaped) none none = .error .typing :=
  ⟨⟨[.left], rfl, rfl⟩, by simp [ArgumentShape, escaped, AdmissibleSchemes], rfl⟩

-- Whole composite slots containing a scheme and higher-kinded schemes
-- without a function tail stay outside this model's admitted argument shapes.
example : run (.bound 0) .unit (pair poly poly) none none = .error .typing := rfl
example : run (.bound 0) .unit (pair poly poly) (some (pair poly poly)) none = .error .typing := rfl
example : run slots .unit (pair (.all (.constructor .star) .unit) (.all (.constructor .star) .unit))
    none none = .error .typing := rfl

end Kio.Surface.Ordinary.SelectionControls

namespace Kio.Surface.Ordinary.Nested.Examples
open Kio.Prime Kio.Surface.Equations

-- A lexical unary type constructor, a pair producer, an opaque generic
-- function, a source returning a scheme, its monomorphic peer and a bare value.
private def atoms : AtomKinds := fun _ => none
private def ks : List Kind := [.constructor .star]
private def body : Ty := .binary .apply (.bound 1) (.bound 0)
private def poly : Ty := .all .star body
private def target : Ty := .binary .apply (.bound 0) .unit
private def result : Ty := .binary .product target target
private def ctx : List Ty := [products (.binary .product (.bound 0) (.bound 0)),
  identity, .binary .arrow .unit poly, target, poly]
private def make : Source := .call (.var 2) .unit
private def generated (side : Side) (source : Source) (outer inner : Option Ty) :=
  run atoms ks ctx side (.var 0) (.var 1) source (.var 3) outer inner
private def enclosing (side : Side) (nested : Term) : Term :=
  .app (.tapp (.var 0) target) (packet side nested (.var 3))
private def after (side : Side) (source : Source) :=
  enclosing side (.tapp (.app (.tapp (.var 1) poly) source.term) .unit)
private def before (side : Side) :=
  enclosing side (.app (.tapp (.var 1) target) (.tapp make.term .unit))

-- Both placements are well typed. The nested call has a different type
-- argument and the only contextual type application has moved.
example (side : Side) : infer atoms ks ctx (after side make) = some result ∧
    infer atoms ks ctx (before side) = some result ∧ after side make ≠ before side := by
  cases side <;> exact ⟨rfl, rfl, by intro h; cases h⟩

example (side : Side) : generated side make none none = some (after side make, result) ∧
    generated side make (some target) none = some (after side make, result) ∧
    generated side make none (some poly) = some (after side make, result) ∧
    generated side make none (some target) = some (before side, result) := by
  cases side <;> exact ⟨rfl, rfl, rfl, rfl⟩

example (side : Side) : generated side (.path 4) none none = some (after side (.path 4), result) ∧
    generated side (.path 4) (some target) none = some (after side (.path 4), result) ∧
    generated side (.path 4) none (some target) = none ∧
    generated side make (some .unit) none = none := by
  cases side <;> exact ⟨rfl, rfl, rfl, rfl⟩

example (side : Side) :
    contextual atoms ks ctx side (.var 0) (.var 1) make (.var 3) result =
      some (after side make, result) := by
  cases side <;> rfl

-- Checking the generated stage excludes the alternative with the same type.
example : generated .left make none none ≠ some (before .left, result) := by
  change some (after .left make, result) ≠ some (before .left, result)
  intro h
  cases h

-- No single substitution makes both occurrences agree.
private def polyArrow := Ty.all .star (.binary .arrow (.bound 0) (.bound 0))
private def clash := Ty.binary .arrow .unit .bottom
example : run atoms ks [products .unit, identity, polyArrow, clash]
    .right (.var 0) (.var 1) (.path 2) (.var 3) none none = none := rfl

example : run atoms ks [products .unit, identity, .all .star .unit, .unit]
    .left (.var 0) (.var 1) (.path 2) (.var 3) none none = none := rfl

def write (path : String) : IO Unit := do
  let render (t : Term) := blockText ["pair", "copy", "make", "other", "bare"] t ["F"]
  let emit (t : Term) : IO String := do
    let .app callee (.pair l r) := t | throw (IO.userError "expected a pair operand")
    let ty := Source.typeIn ["F"] target
    return s!"{render callee}(__pair__[{ty}][{ty}]({render l}, {render r}))"
  let mut rows := ""
  for (name, side) in [("left", Side.left), ("right", Side.right)] do
    let some (inferred, _) := generated side make none none |
      throw (IO.userError "missing inferred nested call")
    let some (early, _) := generated side make (some target) (some target) |
      throw (IO.userError "missing explicitly specialized nested call")
    rows := rows ++ s!"{name}\t{← emit inferred}\t{← emit early}\n"
  IO.FS.writeFile path rows

end Kio.Surface.Ordinary.Nested.Examples

#print axioms Kio.Surface.Ordinary.selects_iff
#print axioms Kio.Surface.Ordinary.selection_origin
#print axioms Kio.Surface.Ordinary.selection_agreement
#print axioms Kio.Surface.Ordinary.Nested.specialize
#print axioms Kio.Surface.Ordinary.Nested.placement
#print axioms Kio.Surface.Ordinary.Nested.enclosing_result
#print axioms Kio.Surface.Ordinary.Nested.written_inner
#print axioms Kio.Surface.Ordinary.Nested.bare_rejected
#print axioms Kio.Surface.Ordinary.Nested.conflict
#print axioms Kio.Surface.Ordinary.Nested.phantom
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
  let [out, returned, nested] := args | throw (IO.userError "expected sample table paths")
  OrdinaryCases.write out
  OrdinaryCases.writeReturned returned
  Kio.Surface.Ordinary.Nested.Examples.write nested
