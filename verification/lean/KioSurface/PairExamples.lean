import KioSurface.Equations
import KioPrime.Render

open Kio.Prime Kio.Surface Kio.Surface.Equations Kio.Prime.Examples

namespace PairCases

private def unary := Ty.binary .arrow .unit .unit
private def tuple (a b : Ty) := Ty.binary .product a b
private def left := Shape.slot 0
private def right := Shape.slot 1
private def product := Shape.product left right
private def identity := Body.lambda (.explicit (.var 0))
private def annotated := Body.explicit (.lam .unit (.var 0))
private def unit := Body.explicit .unit
private def action := Body.explicit (.app (.var 1) .unit)

structure Sample where
  name : String
  leftBody : Body := identity
  rightBody : Body := identity
  headers : List Binding := []
  links : List Link := []
  ground : List Ground := []
  observation : Option (Shape × List Side) := none
  /-- Index of the quoted callback whose result is actually submitted as a
      candidate. These controls supply a body that synthesizes independently.
      The two-slot solver itself takes the completed evidence as its input. -/
  producer : Option Nat := none
  expected : Nat := 0

private def alias := [(0, 1)]
private def rightArrow := [(right, unary)]
private def split := [(product, tuple .unit unary)]

def samples : List Sample := [
  {name := "sibling", links := alias, ground := rightArrow},
  {name := "reverse-transcript", links := alias, ground := rightArrow},
  {name := "reverse-link", links := [(1,0)], ground := [(left, unary)]},
  {name := "whole", leftBody := action, ground := split},
  {name := "separate", leftBody := action, ground := [(left, .unit), (right, unary)]},
  {name := "known-head", leftBody := action, ground := split, observation := some (product, [])},
  {name := "unknown-child", leftBody := action, ground := split, observation := some (right, []), expected := 15},
  {name := "left-child", headers := [(0,.unit)], leftBody := action, ground := split,
    observation := some (product, [.left])},
  {name := "right-child", headers := [(0,.unit)], leftBody := action, ground := split,
    observation := some (product, [.right]), expected := 15},
  {name := "unanchored", links := alias, expected := 14},
  {name := "slot-only", rightBody := annotated, links := alias},
  {name := "observe-independent", rightBody := annotated, links := alias, observation := some (right, [])},
  {name := "observe-linked", rightBody := annotated, links := alias, observation := some (left, []), expected := 15},
  {name := "unlinked", rightBody := annotated, expected := 14},
  {name := "producer", rightBody := annotated, links := alias, producer := some 1},
  {name := "outer-header", links := alias, headers := [(1, unary)]},
  {name := "conflict", leftBody := unit, links := alias, ground := split, expected := 14},
  {name := "same-closed", links := alias, ground := [(product, tuple unary unary)]}
]

private def run (s : Sample) : Nat × String := Id.run do
  let supplied := [(0, s.leftBody), (1, s.rightBody)].filterMap fun (i, body) =>
    if s.headers.any (fun b => b.1 == i) then none else
      (body.independentResult (fun _ => none) [] [unary]).map fun t => (i, t)
  let headers := s.headers ++ supplied
  let header (i : Nat) := (headers.find? (fun b => b.1 == i)).map Prod.snd
  if let some (shape, path) := s.observation then
    if (viewAt header shape path).isNone then return (15, "")
  let mut known := s.ground ++ headers.map (fun b => (Shape.slot b.1, b.2))
  if let some i := s.producer then
    let body := if i = 0 then s.leftBody else s.rightBody
    let some (_, t) := complete (fun _ => none) [] [.unit, unary] none body | return (14, "")
    known := (Shape.slot i, t) :: known
  let some (term, _) := finishPair (fun _ => none) [] [unary]
    s.links known s.leftBody s.rightBody | return (14, "")
  return (0, termText ["action"] term)

example : samples.all (fun s => (run s).1 == s.expected) := by decide

-- A conflicting third class cannot partly publish even if the caller asks
-- for two already-closed fields. Repeated occurrences refer to the same slot.
example : solvable [] [(.product right right, tuple .unit unary)] = false := by decide
example : (finishPair (fun _ => none) [] [] []
    ([(left,.unit), (right,.unit), (.slot 2, .unit), (.slot 2,.bottom)])
    unit unit).isNone := by decide
example : resolve [(2,1), (0,2)] [(1,.unit)] 0 = some (some .unit) := by decide
example : resolve [(0,1)] [] 0 = some none := by decide

def write (dir : String) : IO Unit := do
  IO.FS.writeFile dir (String.join (samples.map fun s =>
    let (rc, term) := run s
    s!"{s.name}\t{rc}\t{term}\n"))

end PairCases

#print axioms Kio.Surface.Equations.solvable_iff
#print axioms Kio.Surface.Equations.viewAt_agrees
#print axioms Kio.Surface.Equations.finishPair_iff
#print axioms Kio.Surface.Equations.finishPair_typed

def main (args : List String) : IO Unit := do
  let [out] := args | throw (IO.userError "expected sample table path")
  PairCases.write out
