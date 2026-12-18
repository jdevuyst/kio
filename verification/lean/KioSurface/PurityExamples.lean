import KioSurface.LocalEvaluation

open Kio.Backend.Purity

#print axioms free
#print axioms declared
#print axioms untrusted
#print axioms quiet
#print axioms inert
#print axioms stage
#print axioms ordered

#print axioms strong
#print axioms ready
#print axioms Ready.step
#print axioms noCall
#print axioms returns
#print axioms delivered

namespace Client
open Kio.Prime Kio.Backend Normalization.Modules

private def fn := Ty.binary .arrow .unit .unit
private def arg := Ty.binary .arrow (.bound 0) (.bound 0)
private def scheme := Ty.all .star (.binary .arrow arg arg)
private def ports : Layout := [(30, fn)]
private def library : UnitPlan := ⟨ports, [
    (10, ⟨scheme, .tlam .star (.lam arg (.lam (.bound 0) (.app (.var 1) (.var 0))))⟩),
    (11, ⟨fn, .lam .unit (.app (.var 2) (.var 0))⟩)]⟩
private def needs : Layout := [(10, scheme), (11, fn)]
private def apply (callback : Term) :=
  Term.app (.app (.tapp (.var 0) .unit) callback) .unit
private def save := Term.letE (apply (.lam .unit (.var 0))) (.var 2)
private def marked := push false (push true (fun _ => false))
private def test (e : Term) :=
  inspect marked needs (available ports [library]) e

-- Calling the pure provider on a local identity and returning a host
-- callback is safe. Passing that same callback to the provider is not.
example : test save = true := rfl
example : test (apply (.var 1)) = false := rfl
example : test (.app save .unit) = false := rfl
example : certify (assemble ports [library]) [true, true] (fun _ => false) = none := rfl
example : Interaction.run 32 (Interaction.client ports [library] needs save) [] =
    some ([], some (.lam (.app (.var 1) (.var 0)))) := by decide +kernel
example : Interaction.run 32 (Interaction.client ports [library] needs (apply (.var 1))) [] =
    some ([(.var 0, .unit)], none) := by decide +kernel
example : Interaction.run 32 (Interaction.client ports [library] needs (.app save .unit)) [] =
    some ([(.var 0, .unit)], none) := by decide +kernel

theorem deferred :
    ∃ v, Host.History (Host.linked ports [library] needs save) [] [] (some v) ∧
      Host.Value v ∧ HasType (fun _ => none) [] (types ports) v fn ∧
      ∃ n, ∀ m, Interaction.run m (Interaction.client ports [library] needs save) [] =
        if n ≤ m then some ([], some (Machine.lower v)) else none := by
  refine delivered (flags := [true, false]) (marked := marked) ?_ ?_ rfl rfl rfl
  · exact .next (List.Subset.refl _) rfl .done
  · intro item h
    simp [needs] at h
    rcases h with rfl | rfl <;> decide +kernel

#print axioms deferred

end Client

private def ambient (i : Nat) := i % 2 == 0

-- A pure higher-order function that calls its argument.
private def applyOnce : Expr := .fn (.call (.ref 0) .literal)
private def delayed : Expr := .fn (.call (.ref 2) .literal)
private def effects : Env Value := fun i => if ambient i then .data else .host

example : Fits ambient effects := by
  intro i safe
  simp only [effects, safe, ↓reduceIte]
  exact .data

example : analyze false ambient delayed = true := rfl
example : analyze true ambient delayed = false := rfl
example : analyze false ambient (.call applyOnce delayed) = false := rfl
example : run 5 effects (.call applyOnce delayed) = .request := rfl
example : analyze false ambient (.call applyOnce (.fn (.ref 0))) = true := rfl

example : run 5 effects (.call applyOnce (.fn (.ref 0))) = .done .data := rfl

-- A selected closure can still make a request after the choice has returned.
private def choice (left : Bool) := Expr.cases (.inject left (.ref 1))
    (.fn (.call (.ref 1) .literal)) (.fn (.ref 0))
example : analyze false ambient (choice true) = true := rfl
example : analyze true ambient (choice true) = false := rfl
example : run 6 effects (.call (choice true) .literal) = .request := rfl
example : run 6 effects (.call (choice false) .literal) = .done .data := rfl

private def conditional (left : Bool) :=
  Expr.cond (.inject left .literal) .literal (.call (.ref 1) .literal)
example : analyze false ambient (conditional true) = false := rfl
example : run 5 effects (conditional true) = .done .data := rfl
example : run 5 effects (conditional false) = .request := rfl

private def encode : Expr → String
  | .ref i => s!"ref {i}"
  | .literal => "literal"
  | .fn b => s!"fn {encode b}"
  | .call f x => s!"call {encode f} {encode x}"
  | .bind x b => s!"bind {encode x} {encode b}"
  | .seq x b => s!"seq {encode x} {encode b}"
  | .pair x y => s!"pair {encode x} {encode y}"
  | .project _ x => s!"project {encode x}"
  | .inject _ x => s!"inject {encode x}"
  | .cases x l r => s!"cases {encode x} {encode l} {encode r}"
  | .cond x l r => s!"cond {encode x} {encode l} {encode r}"
  | .unknown => "unknown"

private def subjects : List Expr :=
  [.literal, .unknown, .ref 0, .ref 1, .ref 2, .ref 3,
   choice true, conditional false, .fn (.ref 0), delayed, applyOnce, .call applyOnce delayed,
   .call (.ref 0) (.ref 1), .call (.ref 1) .literal,
   .bind (.ref 1) (.call (.ref 0) .literal),
   .bind .literal (.bind (.ref 2) (.call (.ref 1) .literal)),
   .cases (.inject true (.ref 1)) (.call (.ref 0) .literal) .literal,
   .seq (.bind .literal (.ref 0)) (.call (.ref 0) .literal)]

def main (args : List String) : IO Unit := do
  let [path] := args | throw (IO.userError "expected output file")
  IO.FS.withFile path .write fun out => do
    for x in subjects do
      for y in subjects do
        for t in [Expr.call x y, .pair x y, .seq x y, .bind x y,
                  .cond x y .literal, .cond x .literal y,
                  .cases x y .literal, .cases x .literal y,
                  .fn (.call x y), .project true (.pair x y), .inject true (.bind x y)] do
          out.putStrLn s!"{analyze false ambient t} {analyze true ambient t} {encode t}"
