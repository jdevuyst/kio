import KioPrime.Typing
import KioPrime.Source

open Kio.Prime

namespace Witness

/-- The compiler reads the same types that the model checks. Source names
    belong to each declaration, so the callee and caller may both bind Y. -/
structure Case where
  name : String
  calleeBinders : List (String × Kind)
  body : Ty
  callerBinders : List (String × Kind)
  args : List Ty
  resultBinders : List (String × Kind)
  resultBody : Ty
  expected : Bool

private def close (bs : List (String × Kind)) (t : Ty) : Ty :=
  bs.foldr (fun b body => .all b.2 body) t

private def brackets (bs : List (String × Kind)) : String :=
  String.join (bs.map (fun b => Source.bracket b.1 b.2))

private def names (bs : List (String × Kind)) : List String := (bs.map Prod.fst).reverse

def source (c : Case) : String := Id.run do
  let body := Source.typeIn (names c.calleeBinders)
  let caller := Source.typeIn (names c.callerBinders)
  let result := Source.typeIn (names c.resultBinders ++ names c.callerBinders) c.resultBody
  let argText := String.join (c.args.map (fun t => "[" ++ caller t ++ "]"))
  let bs := brackets c.calleeBinders
  let (declaration, reference) := match c.body with
    | .binary .arrow dom cod => ("poly" ++ bs ++ "(arg: " ++ body dom ++ ") -> " ++ body cod, "poly")
    | t => ("poly() -> " ++ bs ++ " " ++ body t, "poly()")
  return "mod api;\nhost fn " ++ declaration ++ ";\npub fn keep" ++ brackets c.callerBinders ++
    "() -> " ++ brackets c.resultBinders ++ " " ++ result ++ " { " ++ reference ++ argText ++ " }\n"

def agrees (c : Case) : Bool :=
  let ks := (c.callerBinders.map Prod.snd).reverse
  let call := c.args.foldl Term.tapp (.var 0)
  let scheme := close c.calleeBinders c.body
  let result := close c.resultBinders c.resultBody
  admissibleSchemes scheme && admissibleSchemes result && c.args.all admissibleSchemes &&
    kindOf (fun _ => none) [] scheme == some .star &&
    kindOf (fun _ => none) ks result == some .star &&
    infer (fun _ => none) ks [scheme] call == some result

private def prod (a b : Ty) := Ty.binary .product a b
private def arrow (a b : Ty) := Ty.binary .arrow a b
private def unary (a : Ty) := Ty.binary .apply a .unit

def cases : List Case := Id.run do
  let x := Ty.bound 1
  let y := Ty.bound 0
  let pair := prod x y
  let ordinary := [("X", Kind.star), ("Y", .star)]
  let caller := [("Y", Kind.star)]
  let rest := [("Z", Kind.star)]
  let unaryKind := Kind.constructor .star
  let hkt := [("X", unaryKind), ("Y", unaryKind)]
  let fn := arrow pair x
  let bad := prod y y
  return [
    ⟨"arrow", ordinary, fn, caller, [y], rest, fn, true⟩,
    ⟨"captured-arrow", ordinary, fn, caller, [y], rest, arrow bad y, false⟩,
    ⟨"product", ordinary, pair, caller, [y], rest, pair, true⟩,
    ⟨"captured-product", ordinary, pair, caller, [y], rest, bad, false⟩,
    ⟨"swapped-product", ordinary, pair, caller, [y], rest, prod y x, false⟩,
    ⟨"saturated-type-keeps-arrow", [("X", .star)], arrow .unit y,
      caller, [y], [], arrow .unit y, true⟩,
    ⟨"type-application-does-not-call-unit", [("X", .star)], arrow .unit y,
      caller, [y], [], y, false⟩,
    -- X is phantom, so wrong-kind specialization alone makes this fail.
    ⟨"wrong-kind", hkt, arrow (unary y) .unit, caller,
      [y], [("Z", unaryKind)], arrow (unary y) .unit, false⟩,
    ⟨"higher-kinded", hkt, arrow (prod (unary x) (unary y)) (unary x),
      [("Y", unaryKind)], [y], [("Z", unaryKind)], arrow (prod (unary x) (unary y)) (unary x), true⟩,
    ⟨"captured-higher-kinded", hkt, arrow (prod (unary x) (unary y)) (unary x),
      [("Y", unaryKind)], [y], [("Z", unaryKind)], arrow (prod (unary y) (unary y)) (unary y), false⟩,
    ⟨"incomplete-higher-kinded", [("F", unaryKind)], .unit,
      [("G", unaryKind)], [y], [], .unit, false⟩,
    ⟨"proper-kind-universal-without-function", [("T", .star)], .unit,
      [], [.unit], [], .unit, true⟩,
    ⟨"two-brackets", ordinary ++ [("Z", .star)], prod (.bound 2) (prod x y),
      caller ++ [("Q", .star)], [x, y], [("W", .star)], prod (.bound 2) (prod x y), true⟩,
    ⟨"replacement-retains-caller", ordinary ++ [("Z", .star)], prod (.bound 2) (prod x y),
      caller ++ [("Q", .star)], [x, y], [("W", .star)], prod x (prod x y), false⟩]

example : cases.all (fun c => agrees c == c.expected) = true := by decide

-- The term under the inner type abstraction still refers to the outer type.
example : infer (fun _ => none) [] []
    (.tlam .star (.lam (.bound 0) (.tlam .star (.var 0)))) =
    some (.all .star (.binary .arrow (.bound 0) (.all .star (.bound 1)))) := rfl

def malformedContext : List Ty := [.all .star (.binary .arrow .unit (.bound 1))]

example : infer (fun _ => none) [] malformedContext (.app (.tapp (.var 0) .unit) .unit) =
    some (.bound 0) := rfl

example : ¬ WellKindedContext (fun _ => none) [] malformedContext := by
  intro context
  have kind := kind_complete (context (.all .star (.binary .arrow .unit (.bound 1)))
    (by simp [malformedContext]))
  simp [kindOf] at kind

example : infer (fun _ => none) [] [] (.app .unit .unit) = none := rfl

example : kindOf (fun _ => none) [.constructor (.constructor .star)]
    (.binary .apply (.binary .apply (.bound 0) .unit) .bottom) = some .star := rfl

example : kindOf (fun _ => none) [] (.all (.constructor .star) .unit) = some .star := rfl

example : admissibleSchemes (.binary .product .unit (.all (.constructor .star) .unit)) = false := rfl

end Witness

#print axioms Kio.Prime.specialize_iff
#print axioms Kio.Prime.free_replaced
#print axioms Kio.Prime.subst_kind
#print axioms Kio.Prime.infer_iff
#print axioms Kio.Prime.HasType.result_kind
#print axioms Kio.Prime.admissibleSchemes_iff

/-- Emit each compiler input and the model's answer for it. -/
def main (args : List String) : IO Unit := do
  let [dir] := args | throw (IO.userError "expected a witness output directory")
  for c in Witness.cases do
    let out := System.FilePath.mk dir / c.name
    if ← out.pathExists then throw (IO.userError s!"witness directory already exists: {out}")
    let input := Witness.source c
    IO.FS.createDirAll out
    IO.FS.writeFile (out / "api.kio") input
    IO.FS.writeFile (out / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
    IO.FS.writeFile (out / "expected.exit") (if Witness.agrees c then "0\n" else "14\n")
    if c.name == "incomplete-higher-kinded" then
      IO.FS.writeFile (out / "expected.diagnostic") "must bind a complete function scheme\n"
