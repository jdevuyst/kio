import KioPrime.Sums
import KioPrime.Render

open Kio.Prime Kio.Prime.Sums Kio.Prime.Examples

namespace SumExamples

private abbrev x := Ty.bound 0
private abbrev l := Term.var 0
private abbrev r := Term.var 1
private abbrev e := Term.var 2
private def constants := [injectionScheme .left, injectionScheme .right, eliminationScheme]
private def names := ["__left__", "__right__", "__either__", "payload", "backup"]

/-- The right-associated product supplied to a call has concrete comma
    separators in Kio′. A standalone surface tuple literal is a different form. -/
private def arguments : Term → List String
  | .pair first rest => blockText names first ["X"] :: arguments rest
  | last => [blockText names last ["X"]]

private def source (term : Term) : String :=
  match term with
  | .app f packet => "(" ++ blockText names f ["X"] ++ ")(" ++
      String.intercalate ", " (arguments packet) ++ ")"
  | _ => blockText names term ["X"]

private def writeCase (dir : System.FilePath) (name params : String) (ctx : List Ty)
    (term : Term) (expected : Ty) (accepted : Bool) : IO System.FilePath := do
  let ks := [Kind.star]
  let answer := infer (fun _ => none) ks ctx term == some expected
  unless answer == accepted do throw (IO.userError s!"unexpected modeled verdict for {name}")
  let out := dir / ("sum-" ++ name)
  if ← out.pathExists then throw (IO.userError s!"duplicate sum case {name}")
  IO.FS.createDirAll (out / "src")
  IO.FS.writeFile (out / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
  IO.FS.writeFile (out / "src" / "api.kio") ("mod api;\nimport __intrinsics__;\n" ++
    "pub fn witness[X](" ++ params ++ ") -> " ++ Source.typeIn ["X"] expected ++ " { " ++
    source term ++ " }\n")
  IO.FS.writeFile (out / "expected.exit") (if answer then "0\n" else "14\n")
  if !answer then
    let diagnostic := match name with
      | "inactive-domain" => "expected `.`, found `X`"
      | "inactive-result" => "expected `X`, found `.`"
      | _ => "type mismatch"
    IO.FS.writeFile (out / "expected.diagnostic") (diagnostic ++ "\n")
  return out

private def residual (a : Ty) : Ty :=
  .all .star (.all .star (eliminationType a (.bound 1) (.bound 0)))

def write (dir : System.FilePath) : IO Unit := do
  let _ ← writeCase dir "partial" "" constants (.tapp e x) (residual (.bound 2)) true
  let _ ← writeCase dir "captured-outer-type" "" constants (.tapp e x) (residual (.bound 1)) false
  let payload := Term.var 3
  let identity := Ty.all .star (.binary .arrow (.bound 0) (.bound 0))
  let _ ← writeCase dir "polymorphic-right" "payload: [T] T -> T" (constants ++ [identity])
    (inject r x identity payload) (.binary .sum x identity) true
  let ctx := constants ++ [x, x]
  -- In each handler, index zero is the lambda argument. The right branch
  -- captures 'backup' from the enclosing ordinary function.
  let left := Term.lam x (.var 0)
  let right := Term.lam x (.var 5)
  for side in [Side.left, .right] do
    let name := if side == .left then "left" else "right"
    let injection := inject (side.select l r) x x payload
    let out ← writeCase dir name "payload: X, backup: X" ctx
      (eliminate e x x x injection left right) x true
    let called := fun (f : Term) => blockText names (.app f payload) ["Opaque"]
    IO.FS.writeFile (out / "selected.kio-expr") (called (side.select left right))
    IO.FS.writeFile (out / "other.kio-expr") (called (side.select right left))
  -- The left injection still requires a right handler . -> X.
  let scrutinee := inject l x .unit payload
  let correct := Term.lam .unit (.var 4)
  let badDomain := Term.lam x (.var 4)
  let badResult := Term.lam .unit .unit
  let _ ← writeCase dir "heterogeneous" "payload: X" (constants ++ [x])
    (eliminate e x .unit x scrutinee left correct) x true
  let _ ← writeCase dir "inactive-domain" "payload: X" (constants ++ [x])
    (eliminate e x .unit x scrutinee left badDomain) x false
  let _ ← writeCase dir "inactive-result" "payload: X" (constants ++ [x])
    (eliminate e x .unit x scrutinee left badResult) x false

end SumExamples

#print axioms Kio.Prime.Sums.elimination_after_one
#print axioms Kio.Prime.Sums.elimination_after_two
#print axioms Kio.Prime.Sums.injection_iff
#print axioms Kio.Prime.Sums.elimination_iff
#print axioms Kio.Prime.Sums.dispatch_preserves

def main (args : List String) : IO Unit := do
  let [dir] := args | throw (IO.userError "expected case directory")
  SumExamples.write dir
