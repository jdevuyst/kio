import KioPrime.Component
import KioPrime.Render

open Kio.Prime Kio.Prime.Normalization Kio.Prime.Positivity

open Component

private abbrev unary (_ : Unit) := 1
private def slotN : Numbering unary := fun _ _ => 0
private def fieldsN : List (Field unary) := [⟨(), 0⟩]
private theorem covered : covers slotN fieldsN := by
  intro m i
  have h : i = 0 := Subsingleton.elim _ _
  subst i
  rfl

-- Nest[A] = A | Nest[Nest[A]]. The recursive calls use different arguments.
private def nest : Body unary := fun m =>
  .sum (.param 0) (.member m fun _ => .member m fun _ => .param 0)

private theorem nest_sign : inferTable (rows slotN fieldsN nest) = [.pos] := by decide +kernel

private def atUnit (i : Candidate) : Index unary := ⟨(), fun _ _ => i⟩

theorem nesting : ∃ x : Indexed Incl, ∀ i, Candidate.either i (x.get (x.get i)) = x.get i := by
  obtain ⟨x, hx⟩ := equations_hold nest covered (by intro; rw [nest_sign]; rfl)
  have respects : ∀ {i j}, Incl i j → Incl (x.get (atUnit i)) (x.get (atUnit j)) := by
    intro i j le
    apply x.respects
    apply Change.args
    intro _ s h
    cases s with
    | pos => exact fun _ => le
    | neg => rw [nest_sign] at h; contradiction
  exact ⟨⟨fun i => x.get (atUnit i), respects⟩, fun i => hx () (fun _ _ => i)⟩

private abbrev two (_ : Bool) := 1
private def slotPair : Numbering two := fun m _ => if m then 1 else 0
private def fieldsPair : List (Field two) := [⟨false, 0⟩, ⟨true, 0⟩]
private def pairBody : Body two
  | false => .member true fun _ => .param 0
  | true => .sum (.arrow (.param 0) (.constant trivial)) (.member false fun _ => .param 0)

example : inferTable (rows slotPair fieldsPair pairBody) = [.neg, .neg] := by decide +kernel

example : ∃ x : Indexed (Change (localSlots slotPair) (inferTable (rows slotPair fieldsPair pairBody))),
    ∀ m args, evaluate x.get args (fun _ => trivial) (pairBody m) [] = x.get ⟨m, args⟩ := by
  apply equations_hold
  · intro m i
    have h : i = 0 := Subsingleton.elim _ _
    subst i
    cases m <;> rfl
  · intro m; cases m <;> rfl

private def inDomain : Body unary := fun m =>
  .arrow (.member m fun _ => .param 0) (.constant trivial)

private def inAbstract : Body unary := fun m =>
  .apply (.param 0) (.member m fun _ => .param 0)

private def acceptsOne (b : Body unary) :=
  check (positions (inferTable (rows slotN fieldsN b))) .pos
    (marked recursive (shape (localSlots slotN) (b ())))

example : acceptsOne inDomain = false := rfl
example : acceptsOne inAbstract = false := rfl
example : acceptsOne nest = true := by decide +kernel

#print axioms Component.ordered
#print axioms Component.inferred
#print axioms Component.equations_hold
#print axioms Component.arguments_exact
#print axioms Component.instantiate
#print axioms nesting

-- A polymorphic identity specialized at its own type under a lambda.
private def identityType := Ty.all .star (.binary .arrow (.bound 0) (.bound 0))
private def identityTerm := Term.tlam .star (.lam (.bound 0) (.var 0))
private def trial := Term.lam .unit (.tapp identityTerm identityType)
example : Acc (fun u v => CompatibleStep v u) trial :=
  strongNormalization (infer_sound (atoms := fun _ => none) (ks := []) (ctx := [])
    (t := .binary .arrow .unit (.binary .arrow identityType identityType)) trial rfl)

#print axioms Expr.Step.substitute
#print axioms simulation
#print axioms Candidate.introArrow
#print axioms interp_subst
#print axioms fundamental
#print axioms strongNormalization
#print axioms closedEvaluation
#print axioms Normalization.noClosedBottom
#print axioms linkedNormalization
#print axioms hidden_mono
#print axioms erase_expose
#print axioms Checked.substitution
#print axioms CoreStep.preserves
#print axioms Checked.normalizes
#print axioms positiveComponent

#print axioms Declarations.explicit
#print axioms Declarations.linked
#print axioms Declarations.imports
#print axioms Declarations.entry_normalizes
#print axioms Declarations.use_checked
#print axioms Declarations.stable

open Declarations

private def pairType := Ty.binary .product .unit .unit

private def entries (actual : Ty) : List Entry :=
  [⟨identityType, identityTerm⟩,
   ⟨.binary .arrow .unit pairType, .lam .unit (.pair (.var 0) (.var 0))⟩,
   ⟨.binary .arrow .unit pairType,
    .lam .unit (.app (.tapp (.var 2) actual) (.app (.var 1) (.var 0)))⟩]

private def extra : Entry :=
  ⟨.binary .arrow .unit pairType, .lam .unit (.app (.var 1) (.var 0))⟩

example : accepts (fun _ => none) [] (entries pairType ++ [extra]) = true := by decide
example : accepts (fun _ => none) [] (entries .unit) = false := by decide

private def renderEntry (names : List String) (d : Entry) : String := Id.run do
  let name := "f" ++ toString names.length
  let (binders, scope, ty, term) := match d.signature, d.body with
    | .all k ty, .tlam _ body => (Source.bracket "A" k, ["A"], ty, body)
    | ty, term => ("", [], ty, term)
  let .binary .arrow domain codomain := ty | panic! "expected an arrow"
  let .lam _ body := term | panic! "expected a lambda"
  let render := fun e => Examples.blockText ("x" :: names) e scope
  let value := match body, codomain with
    | .pair l r, .binary .product a b =>
      "__pair__[" ++ Source.typeIn scope a ++ "][" ++ Source.typeIn scope b ++ "](" ++
        render l ++ ", " ++ render r ++ ")"
    | _, _ => render body
  return "pub fn " ++ name ++ binders ++ "(x: " ++ Source.typeIn scope domain ++ ") -> " ++
    Source.typeIn scope codomain ++ " { " ++ value ++ " }"

private def sample (root : System.FilePath) (label : String) (ds : List Entry) : IO Unit := do
  let dir := root / ("declarations-" ++ label)
  if ← dir.pathExists then throw (IO.userError s!"duplicate declaration case {label}")
  IO.FS.createDirAll dir
  let mut names := []
  let mut text := "mod api;\nimport __intrinsics__;\n"
  for d in ds do
    text := text ++ renderEntry names d ++ "\n"
    names := ("f" ++ toString names.length) :: names
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
  IO.FS.writeFile (dir / "api.kio") text
  let ok := accepts (fun _ => none) [] ds
  IO.FS.writeFile (dir / "expected.exit") (if ok then "0\n" else "14\n")
  unless ok do IO.FS.writeFile (dir / "expected.diagnostic") "type mismatch\n"

private def nominalCase (root : System.FilePath) (label source : String) (ok : Bool) : IO Unit := do
  let dir := root / ("component-" ++ label)
  if ← dir.pathExists then throw (IO.userError s!"duplicate component case {label}")
  IO.FS.createDirAll dir
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
  IO.FS.writeFile (dir / "api.kio") ("mod api;\n" ++ source ++ "\n")
  IO.FS.writeFile (dir / "expected.exit") (if ok then "0\n" else "16\n")
  unless ok do IO.FS.writeFile (dir / "expected.diagnostic") "strictly positive position\n"

def main (args : List String) : IO Unit := do
  let [root] := args | throw (IO.userError "expected a case directory")
  sample root "linked" (entries pairType)
  sample root "extended" (entries pairType ++ [extra])
  sample root "wrong-argument" (entries .unit)
  nominalCase root "nested" "rec type { N[A]: A | N[N[A]] { pub mk; pub get } }" (acceptsOne nest)
  nominalCase root "domain" "rec type { N[A]: N[A] -> . { pub mk; pub get } }" (acceptsOne inDomain)
  nominalCase root "abstract" "rec type { N[*F]: F[N[F]] { pub mk; pub get } }" (acceptsOne inAbstract)
  let bothOK := [false, true].all fun m =>
    check (positions (inferTable (rows slotPair fieldsPair pairBody))) .pos
      (marked recursive (shape (localSlots slotPair) (pairBody m)))
  nominalCase root "mutual"
    ("rec { type { N[A]: M[A] { pub mk; pub get } }; " ++
     "type { M[A]: (A -> .) | N[A] { pub mk; pub get } } }") bothOK
