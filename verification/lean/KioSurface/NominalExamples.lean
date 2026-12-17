import KioSurface.BackendNominal

open Kio.Prime.Header Kio.Backend.Typed.Nominal

#print axioms exactSurface
#print axioms stable
#print axioms confinement
#print axioms supports
#print axioms client
#print axioms privateConstructor
#print axioms privateProjector
#print axioms noFabrication
#print axioms noProjection
#print axioms cannotBuild
#print axioms cannotRead
#print axioms roundTripResult
#print axioms sameWitness

private def choices : List (String × Visibility) :=
  [("public", .all), ("scoped", .only [0]), ("private", .hidden)]

def main (args : List String) : IO Unit := do
  let [path] := args | throw (IO.userError "expected surface table path")
  IO.FS.withFile path .write fun stream => do
    for bridge in [true, false] do
      for (o, outer) in choices do
        for (c, ctor) in choices do
          for (p, proj) in choices do
            let s := select bridge ⟨outer, ctor, proj⟩
            stream.putStrLn s!"{bridge} {o} {c} {p} {s.isSome} {constructor s} {projector s} {payload s}"
