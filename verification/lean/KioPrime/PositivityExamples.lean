import KioPrime.PositivityRules

open Kio.Prime.Positivity

#print axioms compose_iff
#print axioms join_iff
#print axioms positive_iff
#print axioms infer_iff
#print axioms check_iff
#print axioms infer_mono
#print axioms table_rank
#print axioms remaining_unused
#print axioms inferTable_length
#print axioms inferTable_stable
#print axioms inferTable_least
#print axioms unknown_slot
#print axioms group_accepts_iff
#print axioms arrow_variance
#print axioms witness_variance
#print axioms positive_monotone
#print axioms group_leastFixed

private abbrev unitShape : Shape := .fixed 0
private abbrev recurrent : Shape := .member 0
private def domain (e : Shape) : Shape := .node .arrow e unitShape
private def applySlot (s : Slot) (arg : Shape) : Shape := .node (.argument s) unitShape arg

example : check (positions []) .pos (domain (domain recurrent)) = true := rfl
example : check (positions []) .pos (domain (.member 1 : Shape)) = false := rfl
example : check (positions []) .pos (.node .underBinder unitShape unitShape : Shape) = true := rfl
example : check (positions []) .pos (applySlot .unknown recurrent) = false := rfl
example : check (positions []) .pos (applySlot (.imported .unused) (applySlot .unknown recurrent)) = true := rfl
example : check (positions []) .pos (applySlot .unknown (applySlot (.imported .unused) recurrent)) = true := rfl
example : infer (positions []) (.node .abstractHead recurrent unitShape) = .inv := rfl
example : infer (positions []) (.node .components recurrent (domain recurrent)) = .inv := rfl

private def indirect := [applySlot (.localSlot 1) recurrent, domain recurrent]
example : sweep (equations indirect) [0, 1] [.unused, .unused] = [.unused, .neg] := rfl

private def name : Variance → String
  | .unused => "unused"
  | .pos => "pos"
  | .neg => "neg"
  | .inv => "inv"

private def writeCase (root : System.FilePath) (label input : String) (ok : Bool) : IO Unit := do
  let dir := root / ("positivity-" ++ label)
  if ← dir.pathExists then throw (IO.userError s!"duplicate positivity case {label}")
  IO.FS.createDirAll (dir / "src")
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
  IO.FS.writeFile (dir / "src" / "api.kio") ("mod api;\n" ++ input ++ "\n")
  IO.FS.writeFile (dir / "expected.exit") (if ok then "0\n" else "16\n")
  unless ok do IO.FS.writeFile (dir / "expected.diagnostic") "strictly positive position\n"

private def single (payload : String) (declarations := "") (binders := "") : String :=
  declarations ++ "rec type { N" ++ binders ++ ": . | (" ++ payload ++ ") { pub mk; pub get } }"

def main (args : List String) : IO Unit := do
  let [path, cases] := args | throw (IO.userError "expected variance table path and case directory")
  unless inferTable indirect == [.neg, .neg] do
    throw (IO.userError "a later parameter did not propagate to the earlier row")
  let vs := [Variance.unused, .pos, .neg, .inv]
  let mut rows := #[]
  for a in vs do
    rows := rows.push s!"positive {name a} {positive a}"
    for b in vs do
      rows := rows.push s!"join {name a} {name b} {name (join a b)}"
      rows := rows.push s!"compose {name a} {name b} {name (compose a b)}"
  IO.FS.writeFile path (String.intercalate "\n" rows.toList ++ "\n")

  let verdict := check (positions []) .pos
  writeCase cases "domain" (single "N -> .") (verdict (domain recurrent))
  writeCase cases "double-domain" (single "(N -> .) -> .") (verdict (domain (domain recurrent)))
  writeCase cases "abstract-slot" (single "F[N[F]]" "" "[*F]") (verdict (applySlot .unknown recurrent))
  writeCase cases "host-slot" (single "Host[N]" "host type Host[A];\n") (verdict (applySlot .unknown recurrent))
  let phantom := "type { Phantom[A]: . { pub mk; pub get } };\nhost type Host[A];\n"
  let t := inferTable [unitShape]
  writeCase cases "phantom-outside" (single "Phantom[Host[N]]" phantom)
    (check (positions t) .pos (applySlot (.localSlot 0) (applySlot .unknown recurrent)))
  writeCase cases "phantom-inside" (single "Host[Phantom[N]]" phantom)
    (check (positions t) .pos (applySlot .unknown (applySlot (.localSlot 0) recurrent)))
  writeCase cases "partial-phantom"
    (single "Drop[N]" "type { Drop[*F]: . { pub mk; pub get } };\n" "[A]")
    (check (positions t) .pos (applySlot (.localSlot 0) recurrent))
  let wrappers := "type { Other[A]: A -> . { pub mk; pub get } };\n" ++
    "type { Wrapper[A]: Other[A] { pub mk; pub get } };\n"
  writeCase cases "indirect-slot" (single "Wrapper[N]" wrappers)
    (check (positions (inferTable indirect)) .pos (applySlot (.localSlot 0) recurrent))
  writeCase cases "mutual-domains"
    "rec { type { N: . | (M -> .) { pub mk; pub get } }; type { M: . | (N -> .) { pub mk; pub get } } }"
    (verdict (domain (.member 1)) && verdict (domain recurrent))
  writeCase cases "erased-edge"
    ("type Drop[X] = .;\n" ++
     "rec { type { N: M -> . { pub mk; pub get } }; type { M: Drop[N] { pub mk; pub get } } }")
    (verdict (domain (.member 1)) && verdict unitShape)
  writeCase cases "transparent-alias" (single "Flip[N]" "type Flip[A] = A -> .;\n")
    (verdict (domain recurrent))
