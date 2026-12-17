import KioSurface.BackendBoolean

open Kio.Backend.Boolean

#print axioms order
#print axioms retains
#print axioms literal
#print axioms operators

private inductive Expr where
  | lit (b : Bool)
  | bound (name : Nat)
  | call

private def shape (condition : Expr) : Expr → Arm
  | .lit false => .low
  | .lit true => .high
  | .bound name => match condition with
    | .bound test => if name = test then .saved else .other
    | _ => .other
  | .call => .other

-- Three names realize every equality pattern among the three positions.
private def choices : List Expr := [.lit false, .lit true, .bound 0, .bound 1, .bound 2, .call]

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected a Boolean operator table path")
  IO.FS.withFile file .write fun out => do
    for c in choices do
      for l in choices do
        for r in choices do
          out.putStrLn (match classify (shape c l) (shape c r) with
            | .neg => "not"
            | .conj => "and left"
            | .disj => "or right"
            | .ordinary => "if")
