import KioSurface.MatchFusion
import KioSurface.Optimization

open Kio.Backend

#print axioms Fusion.dispatch
#print axioms Fusion.no_capture
#print axioms Fusion.preserves
#print axioms Fusion.guarded
#print axioms Fusion.footprint
#print axioms Fusion.inject
#print axioms Optimization.drop
#print axioms Optimization.quiet
#print axioms Optimization.pick
#print axioms Optimization.field
#print axioms Optimization.suffix
#print axioms Optimization.discard
#print axioms Optimization.impossible
#print axioms Optimization.move
#print axioms Optimization.immediate
#print axioms Optimization.nullary
#print axioms Optimization.inverse
#print axioms Optimization.branch
#print axioms Optimization.compose
#print axioms Optimization.reconstruct
#print axioms Optimization.retain
#print axioms Optimization.select
#print axioms Optimization.bindOnce
#print axioms Optimization.thunks
#print axioms Optimization.bounded

open Fusion Optimization

private abbrev Slots (_ : Bool) := Nat

private def inner : Arms Unit Nat Nat Slots (Sigma Slots) :=
  fun i => ⟨i.toNat, id, leaf [] fun _ => ret ⟨i, 0⟩⟩

private def outer (p q : Nat) : Arms Unit Nat Nat Slots Nat :=
  fun j => ⟨3 + j.toNat, id, leaf [if j then q else p] fun xs => ret xs.head!⟩

private instance (p q : Nat) : Decidable (safe inner (outer p q)) := by
  unfold safe inner outer leaf
  exact inferInstanceAs (Decidable (∀ i j : Bool, i.toNat ∉ [if j then q else p]))

private def tick (mask i : Nat) : Operand Unit Nat Nat :=
  if mask.testBit i then ⟨ret i, true, fun _ => ⟨i, rfl⟩⟩
  else ⟨fun s => ⟨[i], s, .ok i⟩, false, by simp⟩

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected optimizer output path")
  IO.FS.withFile file .write fun stream => do
    for p in [:4] do
      for q in [:4] do
        for size in [2, 31, 32, 33, 64] do
          let src : Block Unit Nat Nat (Sigma Slots) := leaf [] fun _ => ret ⟨false, 0⟩
          let fired := (rewrite src inner (outer p q) size 32).2
          stream.putStrLn s!"fusion {p} {q} {size} {fired}"
    for n in [2:7] do
      for mask in [:(2^n)] do
        let items := (List.range n).map (tick mask)
        for i in [:n] do
          let kept := tick mask i
          let later := items.drop (i+1)
          let fired := canPick kept later
          let out := skip (items.take i ++ later) kept.run ()
          let trace := if fired then out.trace else (project (items.take i) kept later ()).trace
          let events := String.intercalate "," (trace.map toString)
          stream.putStrLn s!"pick {n} {mask} {i} {fired} [{events}]"
