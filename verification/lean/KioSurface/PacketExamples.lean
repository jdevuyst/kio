import KioSurface.BackendDomains

open Kio.Backend.Typed Kio.Backend.Typed.Erasure Kio.Backend.Typed.Packets

#print axioms positive
#print axioms cons
#print axioms represented
#print axioms repack
#print axioms noSlots
#print axioms frozen
#print axioms executable
#print axioms recover
#print axioms staging
#print axioms projection
#print axioms partition
#print axioms nativeArgs
#print axioms covered
#print axioms complete
#print axioms Kio.Backend.Typed.Packets.identity
#print axioms lookupSite
#print axioms checkedSite

namespace PacketExamples

def domains : Nat → List Shape
  | 0 => [.unit, .param 0]
  | n+1 =>
    let xs := domains n
    [.unit, .param 0] ++ xs.flatMap fun a => xs.map (Shape.pair a)

/-- Give every leaf a distinct position, including repetitions of unit.
    This is a layout probe, independent of the concrete type of a leaf. -/
def stamp : Shape → Nat → String × Raw Nat × Nat
  | .pair a b, i =>
    let (l, x, j) := stamp a i
    let (r, y, k) := stamp b j
    ("P" ++ l ++ r, .pair x y, k)
  | .unit, i => ("U", .opaque i, i + 1)
  | _, i => ("T", .opaque i, i + 1)

def display : Raw Nat → String
  | .unit => "u"
  | .opaque i => toString i
  | .pair a b => "(" ++ display a ++ "," ++ display b ++ ")"
  | _ => "invalid"

def emit (stream : IO.FS.Handle) (shape : String) (arity : Nat) (xs : List (Raw Nat)) : IO Unit := do
  let some args := adapt arity xs | throw (IO.userError "bad cut")
  let slots := String.intercalate "|" ("s" :: xs.map display)
  let body := String.intercalate "|" ("b" :: args.map display)
  let ids := (List.range xs.length).map (fun i => 10 + 3 * i)
  let ds := groups arity ids
  let checked := String.intercalate "|" ("d" :: ds.map (fun g =>
    String.intercalate "," (g.map toString)))
  stream.putStrLn s!"{shape} {arity} {slots} {body} {checked}"

end PacketExamples

open PacketExamples

def main (args : List String) : IO Unit := do
  let [table] := args | throw (IO.userError "expected packet table path")
  IO.FS.withFile table .write fun stream => do
    emit stream "U" 0 []
    emit stream "Z" 1 []
    for t in domains 3 do
      let (shape, v, _) := stamp t 0
      let some xs := flatten t v | throw (IO.userError "bad domain")
      for cut in [:width t] do
        emit stream shape (cut + 1) xs
