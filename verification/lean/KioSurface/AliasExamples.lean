import KioSurface.AliasRelocation

open Kio.AliasExpansion Kio.StructuralRecursion.Fuel

#print axioms termination
#print axioms reflected
#print axioms Kio.AliasExpansion.unique
#print axioms sound
#print axioms eventually
#print axioms stable
#print axioms Relocation.expansion
#print axioms Relocation.agreement
#print axioms Relocation.preserved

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

namespace Imported

-- Two different aliases named T. The universal binder in Forward,
-- the formal in Local and the alias in each module have separate scopes.
private def binary (a b : Term) := app (app .rigid a) b
private def forward : Alias := ⟨[.base],.base,app .rigid (binary (.formal 0) .rigid)⟩
private def compose : Alias :=
  ⟨[.arrow .base .base,.base],.base,app (.formal 0) (app (.formal 0) (.formal 1))⟩
private def outer : Alias := ⟨[.base],.arrow .base .base,app .rigid (.formal 0)⟩
private def provider : Alias := ⟨[],.base,binary unit unit⟩
private def caller : Alias := ⟨[],.base,binary unit (binary unit unit)⟩
private def own (i : Nat) : Alias := ⟨[],.base,binary (.alias i) (.alias i)⟩
private def relay (f : Nat) : Alias := ⟨[.base],.base,app (.alias f) (.formal 0)⟩
private def cross (a b c : Nat) : Alias :=
  ⟨[.base],.base,app (app (.alias a) (app (.alias b) (.formal 0))) (app (.alias c) (.formal 0))⟩

def before : Table := [forward, compose, outer, provider, own 3, cross 1 2 0, caller, relay 0]

-- Reorder independent declarations, add a new one and move all old slots.
def after : Table :=
  [caller, provider, ⟨[],.base,unit⟩, outer, forward, compose, relay 4, own 1, cross 5 3 4]

def slot (i : Nat) : Nat := [4,5,3,1,7,8,0,6][i]?.getD 0

theorem linked : Relocation.Keeps before after slot := by
  intro i d seen
  obtain ⟨lt,rfl⟩ := List.getElem?_eq_some_iff.mp seen
  change i < 8 at lt
  match i with
  | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 => rfl
  | _+8 => omega

def readings : List (String × Term) :=
  [("T",.alias 6),
   ("ext.T",.alias 3),
   ("ext.Own",.alias 4),
   ("Forwarding[T]",app (.alias 0) (.alias 6)),
   ("Local[ext.T]",app (.alias 7) (.alias 3)),
   ("Derived[T]",app (.alias 5) (.alias 6)),
   ("Derived[ext.T]",app (.alias 5) (.alias 3)),
   ("[T] T -> T",app .rigid (binary .rigid .rigid)),
   ("[T] ext.Forward[T]",app .rigid (app (.alias 0) .rigid)),
   ("[T] ext.Forward[ext.T]",app .rigid (app (.alias 0) (.alias 3))),
   ("[T] Derived[T]",app .rigid (app (.alias 5) .rigid)),
   ("ext.Twice[ext.Wrap[T]][ext.T]",app (app (.alias 1) (app (.alias 2) (.alias 6))) (.alias 3))]

end Imported

#print axioms Imported.linked

def compute (table : Table) (term : Term) : IO Nat := do
  let some t := observe table 100 (.close term []) [] | throw (IO.userError "incomplete expansion")
  let some n := measure false t | throw (IO.userError "unexpected neutral")
  return n

end AliasExamples

open AliasExamples

def main (args : List String) : IO Unit := do
  let [tablePath, imported] := args | throw (IO.userError "expected local and imported alias tables")
  IO.FS.withFile tablePath .write fun stream => do
    for (name, term) in inputs do
      stream.putStrLn s!"{name} {← compute table term}"
  IO.FS.withFile imported .write fun stream => do
    for (name, value) in Imported.readings do
      let original ← compute Imported.before value
      let moved ← compute Imported.after (Relocation.term Imported.slot value)
      unless original == moved do throw (IO.userError s!"{name} changed after relocation")
      stream.putStrLn s!"{name}\t{original}"
