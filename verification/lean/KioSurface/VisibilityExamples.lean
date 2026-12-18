import KioSurface.ReturnedBinders
import KioPrime.Render

open Kio.Prime Kio.Prime.Examples Kio.Surface.Ordinary.Visibility

namespace VisibilityCases

def unary := Ty.binary .arrow .unit .unit
def product := Ty.binary .product .unit .unit

def probes : List (String × Option Ty × Option Ty × Ty) := [
  ("outer-mono", some unary, none, unary),
  ("outer-poly", some scheme, none, unary),
  ("implicit", none, none, unary),
  ("whole", none, none, scheme),
  ("local-mono", none, some unary, unary),
  ("local-poly", none, some scheme, unary),
  ("between", some unary, some scheme, unary),
  ("nonunit", none, none, .binary .arrow product product)]

def input := Term.app (.var 2) .unit
def observe := run (fun _ => none) [] [scheme, .binary .arrow .unit scheme] (.var 0) input

example : header none none (some unary) none = none := rfl
example : observe (some scheme) (some unary) (some unary) = none := rfl
example : observe none none (some (.binary .arrow .unit .bottom)) = none := rfl

def row (probe : String × Option Ty × Option Ty × Ty) : IO String := do
  let (name, outer, inner, expected) := probe
  let some t := observe outer inner (some expected) |
    throw (IO.userError s!"no derivation for {name}")
  let view ← if t.observed == unary then pure "mono"
    else if t.observed == scheme then pure "poly"
    else throw (IO.userError s!"unexpected type observed in {name}")
  let stage ← match t.body, t.operand, t.output with
    | .tapp _ .unit, .app .., .app .. => pure "inside"
    | .app .., .tapp _ .unit, .app .. => pure "between"
    | .app .., .app .., .tapp _ a => pure ("after " ++ Source.typeIn [] a)
    | .app .., .app .., .app .. => pure "unchanged"
    | _, _, _ => throw (IO.userError s!"unexpected type application in {name}")
  return s!"{name}\t{view}\t{stage}\t{blockText ["keep", "supply"] t.output}\n"

open Kio.Surface.Ordinary.ReturnedBinders

def two := selector
def instanceType := Ty.binary .arrow .unit (.binary .arrow product .unit)
def residual := Ty.all .star (.binary .arrow .unit (.binary .arrow (.bound 0) .unit))

def pairs : List (String × Option Ty × Option Ty × Ty) := [
  ("two-inside", some instanceType, none, instanceType),
  ("two-middle", some instanceType, some two, instanceType),
  ("two-outside", none, none, instanceType),
  ("two-complete", none, none, two)]

def select := choose (fun _ => none) [] two

example : select residual none none = none := by decide
example : select instanceType (some residual) none = none := by decide
example : select instanceType (some instanceType) (some residual) = none := by decide
example : select (.binary .arrow .unit (.binary .arrow product product)) none none = none := by decide

def pairRow (probe : String × Option Ty × Option Ty × Ty) : IO String := do
  let (name, outer, inner, expected) := probe
  let some r := select expected outer inner |
    throw (IO.userError s!"no type argument list for {name}")
  let view ← if r.seen == instanceType then pure "mono"
    else if r.seen == two then pure "poly"
    else throw (IO.userError s!"unexpected type read in {name}")
  let stage ← match r.inside, r.middle, r.outside with
    | [.unit, .binary .product .unit .unit], [], [] => pure "inside"
    | [], [.unit, .binary .product .unit .unit], [] => pure "between"
    | [], [], [.unit, .binary .product .unit .unit] => pure "after"
    | [], [], [] => pure "unchanged"
    | _, _, _ => throw (IO.userError s!"unexpected bracket order in {name}")
  let output := term (.var 0) input r
  unless infer (fun _ => none) [] [scheme, .binary .arrow .unit two] output == some expected do
    throw (IO.userError s!"unexpected type for {name}")
  return s!"{name}\t{view}\t{stage}\t{blockText ["keep", "supply"] output}\n"

end VisibilityCases

#print axioms Kio.Surface.Ordinary.Visibility.delay
#print axioms Kio.Surface.Ordinary.Visibility.whole
#print axioms Kio.Surface.Ordinary.Visibility.written
#print axioms Kio.Surface.Ordinary.Visibility.localFirst
#print axioms Kio.Surface.Ordinary.Visibility.blocked
#print axioms Kio.Surface.Ordinary.Visibility.sound
#print axioms Kio.Surface.Ordinary.Visibility.after_call
#print axioms Kio.Surface.Ordinary.Visibility.in_callback
#print axioms Kio.Surface.Ordinary.Visibility.between_calls

#print axioms Kio.Surface.Ordinary.ReturnedBinders.valid
#print axioms Kio.Surface.Ordinary.ReturnedBinders.whole
#print axioms Kio.Surface.Ordinary.ReturnedBinders.checked
#print axioms Kio.Surface.Ordinary.ReturnedBinders.unique
#print axioms Kio.Surface.Ordinary.ReturnedBinders.solve
#print axioms Kio.Surface.Ordinary.ReturnedBinders.stages
#print axioms Kio.Surface.Ordinary.ReturnedBinders.location
#print axioms Kio.Surface.Ordinary.ReturnedBinders.sound

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected visibility table path")
  let singles ← VisibilityCases.probes.mapM VisibilityCases.row
  let pairs ← VisibilityCases.pairs.mapM VisibilityCases.pairRow
  IO.FS.writeFile file (String.join (singles ++ pairs))
