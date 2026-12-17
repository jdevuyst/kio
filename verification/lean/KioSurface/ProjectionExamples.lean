import KioSurface.BackendErasure

open Kio.Backend.Typed Kio.Backend.Typed.Erasure

#print axioms published
#print axioms result

namespace ProjectionExamples

/- Vary which parameter types each slot. With one shared parameter even a
   reference to the wrong export can pass every declaration check. -/
def domain : List Nat → Shape
  | [] => .unit
  | [x] => .param x
  | x :: y :: xs => .pair (.param x) (domain (y :: xs))

def select {g : Shape} : (xs : List Nat) → Nat → Expr g (domain xs) →
    Option ((a : Shape) × Expr g a)
  | [], _, _ => none
  | [x], 0, e => some ⟨.param x, e⟩
  | [_], _ + 1, _ => none
  | x :: _ :: _, 0, e => some ⟨.param x, .left e⟩
  | _ :: y :: xs, i + 1, e => select (y :: xs) i (.right e)

def readSlot : Nat → Nat → Code → Option Code
  | 0, _, _ => none
  | 1, 0, e => some e
  | 1, _ + 1, _ => none
  | _ + 2, 0, e => some (.fst e)
  | n + 2, i + 1, e => readSlot (n + 1) i (.snd e)

def check (xs : List Nat) (pick : Nat) (args : List Nat) (ret slot : Nat) : Bool :=
  match select xs pick .env, readSlot xs.length slot .env with
  | some ⟨_, term⟩, some body => verify term (.arrow (domain args) (.param ret)) body
  | _, _ => false

def accept (xs : List Nat) (pick : Nat) (host name line : String) : Bool := Id.run do
  let h :: f :: values := line.splitOn " " | return false
  unless h == host && f == name do return false
  let some (slot :: decl) := values.mapM String.toNat? | return false
  -- Plain JavaScript publishes a callable without a separate type declaration.
  if host == "js" then
    return decl.isEmpty && check xs pick xs xs[pick]! slot
  let ret :: args := decl | return false
  return check xs pick args ret slot

end ProjectionExamples

open ProjectionExamples

def main (argv : List String) : IO Unit := do
  let [path] := argv | throw (IO.userError "expected projection observations")
  let model := path == "--model-only"
  let rows ← if model then pure #[] else IO.FS.lines path
  let mut pos := 0
  for n in [2:5] do
    for i in [:n] do
      for (xs, variant) in [List.range n, (List.range n).reverse, List.replicate n 0].zipIdx do
        let name := s!"choose{n}{i}{variant}"
        unless check xs i xs xs[i]! i do throw (IO.userError s!"bad model for {name}")
        for j in [:n] do
          if (xs[i]! != xs[j]! && check xs i xs xs[j]! i) ||
              (i != j && check xs i xs xs[i]! j) then
            throw (IO.userError s!"unnoticed change to {name} at {j}")
        unless model do
          for host in ["js", "ts", "python", "java", "go", "rust", "rust-shared", "swift", "haskell"] do
            let some line := rows[pos]? | throw (IO.userError s!"missing {host} {name}")
            unless accept xs i host name line do throw (IO.userError s!"wrong {host} {name} in {line}")
            pos := pos + 1
  unless pos == rows.size do throw (IO.userError "unexpected extra projection")
