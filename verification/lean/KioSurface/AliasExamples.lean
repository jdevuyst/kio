import KioSurface.AliasExpansion

open Kio.AliasExpansion Kio.StructuralRecursion.Fuel

#print axioms termination
#print axioms reflected
#print axioms Kio.AliasExpansion.unique
#print axioms sound
#print axioms eventually
#print axioms stable

namespace AliasExamples

open SortK Term

def table : Table :=
  [⟨[.base], .arrow .base .base, .app .rigid (.formal 0)⟩,
   ⟨[.arrow .base .base, .base], .base,
     .app (.formal 0) (.app (.formal 0) (.formal 1))⟩,
   ⟨[.base], .base, .app (.app .rigid (.formal 0)) (.formal 0)⟩,
   ⟨[.base], .base, .rigid⟩,
   ⟨[.base], .base, .app (.app (.alias 1) (.app (.alias 0) .rigid)) (.formal 0)⟩]

def unit : Term := .rigid
def wrap (t : Term) := app (alias 0) t
def twice (t x : Term) := app (app (alias 1) (wrap t)) x
def dup (t : Term) := app (alias 2) t

def inputs : List (String × Term) :=
  [(".", unit), ("Pair[.][.]", app (app .rigid unit) unit),
   ("Twice[Wrap[.]][.]", twice unit unit),
   ("Twice[Wrap[Dup[.]]][.]", twice (dup unit) unit),
   ("Dup[Twice[Wrap[.]][.]]", dup (twice unit unit)),
   ("Forget[Dup[.]]", app (alias 3) (dup unit)),
   ("Layer[Dup[.]]", app (alias 4) (dup unit)),
   ("Layer[Layer[.]]", app (alias 4) (app (alias 4) unit))]

def compute (term : Term) : IO Nat := do
  let some t := observe table 100 (.close term []) [] | throw (IO.userError "incomplete expansion")
  let some n := measure false t | throw (IO.userError "unexpected neutral")
  return n

end AliasExamples

open AliasExamples

def main (args : List String) : IO Unit := do
  let [tablePath] := args | throw (IO.userError "expected alias table")
  IO.FS.withFile tablePath .write fun stream => do
    for (name, term) in inputs do
      stream.putStrLn s!"{name} {← compute term}"
