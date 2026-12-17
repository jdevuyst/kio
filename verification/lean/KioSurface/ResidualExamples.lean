import KioSurface.Residual

open Kio.Equiv.Residual

#print axioms eliminated
#print axioms sum_eta
#print axioms twice
#print axioms once
#print axioms product_eta
#print axioms restored
#print axioms alpha
#print axioms canonical
#print axioms alpha_classes

namespace ResidualExamples

def encode : Form Nat → String
  | .var n => toString n
  | .bind x n a => (if x = 0 then "l" else "r") ++ toString n ++ encode a
  | .combine _ a b => "p" ++ encode a ++ encode b

def terms : List (Form Nat) :=
  let ids := [0, 1, 2]
  let atoms := ids.map Form.var
  let binders := [0, 1].flatMap fun t =>
    [0, 1].flatMap fun x => atoms.map fun m => Form.bind t x m
  let nested := [0, 1].flatMap fun t =>
    [0, 1].flatMap fun x => binders.map fun m => Form.bind t x m
  let adjacent := binders.flatMap fun l => atoms.map fun r => Form.combine 0 l r
  let capture := [0, 1].flatMap fun x => adjacent.map fun pair => Form.bind 0 x pair
  atoms ++ binders ++ nested ++ adjacent ++ capture

end ResidualExamples

open ResidualExamples

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected comparison path")
  let out ← IO.FS.Handle.mk file .write
  for a in terms do
    for b in terms do
      let (ok, used) := Kio.Equiv.Residual.compare empty empty 0 a b
      out.putStrLn s!"{encode a} {encode b} {ok} {used}"
