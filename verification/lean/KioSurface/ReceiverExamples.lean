import KioSurface.BackendReceivers

open Kio.Backend.Receivers

#print axioms outside
#print axioms shared
#print axioms stable
#print axioms span
#print axioms getter
#print axioms projected

private def suffix (w : Nat) := if w = 1 then "" else toString w

-- Print the type path and value path independently. Both must follow
-- the same list of right edges before an optional left edge.
private def parts (p : Path) : String := Id.run do
  if p.rights = 0 then return "A head -"
  let mut t := "B"
  let mut v := "tail"
  let mut req := []
  for width in hops (p.rights - 1) do
    req := req ++ [t ++ ": __KioRowTail" ++ suffix width]
    t := t ++ ".Right" ++ suffix width
    v := v ++ ".__kioRight" ++ suffix width
  if p.left then
    req := req ++ [t ++ ": __KioRowTail"]
    t := t ++ ".Left"
    v := v ++ ".__kioLeft"
  return t ++ " " ++ v ++ " " ++ if req.isEmpty then "-" else String.intercalate "," req

private def names : List (Option Nat) := [none, some 0, some 1]

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected a receiver table path")
  IO.FS.withFile file .write fun out => do
    let mut choices := #[]
    for i in [0:1025] do
      for n in [i+1, i+2] do
        if n < 2 then continue
        let p := locate i n
        out.putStrLn s!"path {i} {n} {parts p}"
        if i < 32 then
          for nominal in names do
            choices := choices.push (Claim.mk p nominal)
    for a in choices do
      let row := choices.toList.map fun b => if compete a b then '1' else '0'
      out.putStrLn ("pairs " ++ String.ofList row)
