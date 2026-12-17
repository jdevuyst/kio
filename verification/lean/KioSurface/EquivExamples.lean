import KioSurface.Equiv
import KioSurface.EquivReplay
open Kio.Equiv

#print axioms Kio.Equiv.first_error
#print axioms Kio.Equiv.groups
#print axioms Kio.Equiv.partition
#print axioms Kio.Equiv.pass
#print axioms Kio.Equiv.read
#print axioms Kio.Equiv.finite
#print axioms Kio.Equiv.correct
#print axioms Kio.Equiv.compares

#print axioms Kio.Equiv.Replay.found
#print axioms Kio.Equiv.Replay.retain
#print axioms Kio.Equiv.Replay.finish
#print axioms Kio.Equiv.Replay.replay

namespace EquivExamples

def rows (alphabet : List α) : Nat → List (List α)
  | 0 => [[]]
  | n + 1 => (rows alphabet n).flatMap fun xs => alphabet.map (· :: xs)

def groupsLine (xs : List Nat) (bad : Nat) : String :=
  let input := String.join (xs.map toString)
  let arms := xs.zipIdx.map fun (x, i) => Arm.mk i x
  let check := fun (x y : Nat) =>
    if 3*x+y == bad then Except.error bad else .ok (x == y)
  let answer := match group check arms [] with
    | .error e => "!" ++ toString e
    | .ok gs => String.intercalate "," (gs.map fun (g : Group Nat) =>
        String.join ((g.first :: g.rest).map (fun (a : Arm Nat) => toString a.index)))
  s!"g:{input}:{bad}:{answer}\n"

def encode : Term → String
  | .atom x => toString x
  | .pair a b => "p" ++ encode a ++ encode b
  | .apply a b => "a" ++ encode a ++ encode b
  | .specialize a t => "t" ++ encode a ++ toString t
  | .seq a b => "s" ++ encode a ++ encode b

def packets : List Term :=
  [.atom 0, .atom 1, .pair (.atom 0) (.atom 1),
   .pair (.pair (.atom 1) (.atom 2)) (.atom 3),
   .pair (.atom 0) (.pair (.atom 1) (.atom 2)),
   .apply (.atom 0) (.pair (.atom 1) (.atom 2)),
   .specialize (.atom 1) 2, .seq (.atom 1) (.atom 0)]

def packetLine (xs : List Term) : String :=
  s!"p:{String.join (xs.map encode)}:{String.join ((packet xs).map encode)}\n"
end EquivExamples

open EquivExamples

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected comparison path")
  let out ← IO.FS.Handle.mk file .write
  for n in [:7] do
    for xs in rows [0, 1, 2] n do
      for bad in [:10] do out.putStr (groupsLine xs bad)
  for n in [:4] do
    for xs in rows packets n do out.putStr (packetLine xs)
