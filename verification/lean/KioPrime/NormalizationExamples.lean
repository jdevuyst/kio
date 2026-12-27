import KioPrime.Unfolding
import KioPrime.Payloads
import KioPrime.Instantiation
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

-- N[*F] = F[. & .] | N[F]. Every recursive call forwards F.
-- The type argument Pair[A] in the client below still expects its second argument.
namespace Dictionary
open Candidate

private def body : Body unary := fun m =>
  .sum (.apply (.param 0) (.product (.constant trivial) (.constant trivial)))
    (.member m fun _ => .param 0)

private def slot (f : Family) : Index unary := ⟨(), fun _ => f⟩

theorem unfolds : ∃ n : Family → Candidate, ∀ f, n f = either (f [both top top]) (n f) := by
  obtain ⟨x, eq⟩ := equations_hold body covered (by intro m; rfl)
  exact ⟨fun f => x.get (slot f), fun f => (eq () (fun _ => f)).symm⟩

private def pair : Family :=
  fun args => both (args.headD top) (args.tail.headD top)

private def pairWith (a : Candidate) : Family :=
  combine .apply pair (fun _ => a)

theorem pairOrder (a b : Candidate) : pairWith a [b] = both a b := rfl

private def wrap (s : Sums.Side) (v : Expr) :=
  Expr.app Primitive.unit (Primitive.inject s v)

/-- Open a recursive link containing the left injection of Pair[A][. & .].
    Neither the surrounding parameter nor the stored value is fixed. -/
theorem client {Γ : Nat → Candidate} {v : Expr} {a : Candidate}
    (h : Checked Γ v (both a (both top top))) :
    Acc (fun u w => CoreStep w u)
      (.app Primitive.unit (wrap .right (wrap .left (.app Primitive.unit v)))) := by
  obtain ⟨n, eq⟩ := unfolds
  have rule := eq (pairWith a)
  have first : Checked Γ (wrap .left (.app Primitive.unit v)) (n (pairWith a)) :=
    .box rule (.inject (s := .left) (.box rfl h))
  have next : Checked Γ (wrap .right (wrap .left (.app Primitive.unit v))) (n (pairWith a)) :=
    .box rule (.inject (s := .right) first)
  exact (Checked.get rule next).normalizes

private def compare (root : System.FilePath) (label : String) (swap drop : Bool) : IO Unit := do
  let dir := root / ("dictionary-" ++ label)
  if ← dir.pathExists then throw (IO.userError s!"duplicate dictionary case {label}")
  IO.FS.createDirAll (dir / "src")
  let bound := ["A"]
  let later := [". & ."]
  let left := if swap then later ++ bound else bound ++ later
  let next := if drop then ["."] else bound
  let render := fun xs : List String => xs.foldl (fun s arg => s ++ "[" ++ arg ++ "]") "Pair"
  let src := "mod api;\nimport __intrinsics__;\n" ++
    "pub type { Pair[A][B]: A & B { pub mk; pub get } }\n" ++
    "pub rec type { N[*F]: F[. & .] | N[F] { pub mk; pub get } }\n" ++
    "pub fn pack[A](x: A & (. & .)) -> N[Pair[A]] { " ++
      "N.mk[Pair[A]](__left__[Pair[A][. & .]][N[Pair[A]]](Pair.mk[A][. & .](x))) }\n" ++
    "pub fn step[A](n: N[Pair[A]]) -> N[Pair[A]] { " ++
      "N.mk[Pair[A]](__right__[Pair[A][. & .]][N[" ++ render next ++ "]](n)) }\n" ++
    "pub fn open[A](n: N[Pair[A]]) -> " ++ render left ++ " | N[Pair[A]] { N.get[Pair[A]](n) }\n" ++
    "pub fn client[A](x: A & (. & .)) -> Pair[A][. & .] | N[Pair[A]] { " ++
      "open[A](step[A](pack[A](x))) }\n"
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
  IO.FS.writeFile (dir / "src" / "api.kio") src
  let ok := acceptsOne body && left == bound ++ later && next == bound
  IO.FS.writeFile (dir / "expected.exit") (if ok then "0\n" else "14\n")
  unless ok do IO.FS.writeFile (dir / "expected.diagnostic") "type mismatch\n"

private def inside : Tree unary (Fin 1) :=
  .sum (.apply (.param 0) (.bound 0)) (.member () fun _ => .param 0)

private def vault : Body unary := fun _ => .hide 1 inside

private def pairArg := Ty.binary .apply (.atom 0) (.bound 0)

example : kindOf (fun _ => some (.constructor (.constructor .star))) [.star] pairArg =
    some (.constructor .star) := rfl

private def outer : Params unary () → Tree unary Unit :=
  fun _ => Instantiation.argument (fun _ => pair) pairArg

private def enclose (s : Sums.Side) (v : Expr) :=
  Normalization.wrap 1 (Primitive.inject s v)

/-- Pack with a product witness and recursively repackage with a unit
    witness. The first argument of Pair still belongs to the caller. -/
theorem readCaptured {x : Index unary → Candidate} (eq : Linkage.Equation vault x)
    {Γ : Nat → Candidate} {v : Expr} (ρ : Env)
    (h : Checked Γ v (both (ρ 0 []) (both top top))) :
    Checked Γ (.app Primitive.unit (enclose .right (enclose .left (.app Primitive.unit v))))
      (x (slot (pairWith (ρ 0 [])))) := by
  let p : Unit → Family := fun _ => trivial
  have closed : Instantiation.withinScope (fun d i => i < d) 0 (vault ()) :=
    ⟨⟨True.intro, Nat.zero_lt_succ _⟩, fun _ => True.intro⟩
  have first := Instantiation.pack eq p ρ () outer [fun _ => both top top]
    (t := inside) rfl closed (Γ := Γ) (e := Primitive.inject .left (.app Primitive.unit v))
    (.inject (.box rfl h))
  have second := Instantiation.pack eq p ρ () outer [trivial]
    (t := inside) rfl closed (Γ := Γ) (e := Primitive.inject .right _)
    (.inject first)
  have actual := Instantiation.explicitArgs eq p (fun _ => pair) ρ () (fun _ => pairArg) closed
  change x (slot (pairWith (ρ 0 []))) = evaluate x p ρ (Instantiation.supply outer (vault ())) [] at actual
  rw [actual]
  exact Instantiation.project eq p ρ () outer closed second

theorem captured {Γ : Nat → Candidate} {v : Expr} (ρ : Env)
    (h : Checked Γ v (both (ρ 0 []) (both top top))) :
    Acc (fun u w => CoreStep w u)
      (.app Primitive.unit (enclose .right (enclose .left (.app Primitive.unit v)))) := by
  obtain ⟨x, eq⟩ := equations_hold vault covered (by intro m; rfl)
  exact (readCaptured eq ρ h).normalizes

private def checkHidden (root : System.FilePath) (label head tail : String) : IO Unit := do
  let dir := root / ("dictionary-hidden-" ++ label)
  if ← dir.pathExists then throw (IO.userError s!"duplicate hidden case {label}")
  IO.FS.createDirAll (dir / "src")
  let src := "mod api;\nimport __intrinsics__;\n" ++
    "pub type { Pair[A][B]: A & B { pub mk; pub get } }\n" ++
    "pub rec type { N[*F] <X>: F[X] | N[F] { pub mk; pub get } }\n" ++
    "pub fn pack[A](x: A & (. & .)) -> N[Pair[A]] { " ++
      "N.mk[Pair[A]][. & .](__left__[Pair[A][. & .]][N[Pair[A]]](Pair.mk[A][. & .](x))) }\n" ++
    "pub fn step[A](n: N[Pair[A]]) -> N[Pair[A]] { " ++
      "N.mk[Pair[A]][.](__right__[Pair[A][.]][N[Pair[A]]](n)) }\n" ++
    "pub fn open[A](n: N[Pair[A]]) -> . { " ++
      "N.get[Pair[A]](n)[.](.[X](_v: Pair[" ++ head ++ "][X] | N[Pair[" ++ tail ++ "]]) -> . { () }) }\n" ++
    "pub fn client[A](x: A & (. & .)) -> . { open[A](step[A](pack[A](x))) }\n"
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
  IO.FS.writeFile (dir / "src" / "api.kio") src
  let ok := acceptsOne vault && head == "A" && tail == "A"
  IO.FS.writeFile (dir / "expected.exit") (if ok then "0\n" else "14\n")
  unless ok do IO.FS.writeFile (dir / "expected.diagnostic") "type mismatch\n"

end Dictionary

#print axioms Component.specialized
#print axioms Component.forward
#print axioms Component.atFamilies
#print axioms Dictionary.unfolds
#print axioms Dictionary.pairOrder
#print axioms Dictionary.client
#print axioms Instantiation.lifted
#print axioms Instantiation.applied
#print axioms Instantiation.instance_eq
#print axioms Instantiation.project
#print axioms Instantiation.pack
#print axioms Instantiation.meaning
#print axioms Instantiation.explicitArgs
#print axioms Instantiation.closedRow
#print axioms Instantiation.rowView
#print axioms Dictionary.readCaptured
#print axioms Dictionary.captured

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

open Linkage
#print axioms Linkage.scheme_eq
#print axioms Linkage.answer_eq
#print axioms Linkage.constructor
#print axioms Linkage.direct
#print axioms Linkage.expose
#print axioms Linkage.corresponds
#print axioms Linkage.layout
#print axioms Linkage.realizes
#print axioms Linkage.package

#print axioms Intrinsic.Binding.closed
#print axioms Intrinsic.Binding.typed
#print axioms Intrinsic.injection_call
#print axioms Intrinsic.pair_call
#print axioms Intrinsic.fst_call
#print axioms Intrinsic.snd_call
#print axioms Intrinsic.either_call
#print axioms Intrinsic.branch_call
#print axioms Intrinsic.logical_call

namespace Saved
private def slots := Expr.cons Intrinsic.eitherValue Expr.var
private def imports := [("__either__", Sums.eliminationScheme)]
private def context := imports.map Prod.snd
private theorem provided : Bindings (fun _ => none) (fun _ => trivial) nest context slots :=
  .prepend (.external []) (.intrinsic .either)

private def secondType := Ty.binary .product .unit .unit
private def client (swap : Bool) : Entry :=
  let a := if swap then secondType else .unit
  let b := if swap then Ty.unit else secondType
  let call := Term.app (.tapp (.tapp (.var 0) b) .unit) (.var 1)
  ⟨Sums.eliminationType .unit secondType .unit,
    .lam (.binary .product (.binary .sum .unit secondType)
      (.binary .product (.binary .arrow .unit .unit) (.binary .arrow secondType .unit)))
      (.letE (.tapp (.var 1) a) call)⟩

example : accepts (fun _ => none) context [client true] = false := by decide +kernel

theorem terminates : Acc (fun u v => Unfolding.Reduce
    (Unfolding.definitions (Unfolding.imports slots) [client false]) v u)
    (erase (.var 0)) := by
  apply Unfolding.package nest covered _ provided (k := fun _ => none)
    _ (t := (client false).signature)
  · decide +kernel
  · intro m; cases m; decide +kernel
  · decide +kernel

#print axioms terminates

end Saved

namespace Vault
private def pick (i : Nat) := if i = 0 then some () else none
private def base : Env := fun _ => trivial
private def pair := Ty.binary .product
private def tables : Payloads.Table unary pick := fun _ =>
  ⟨0, rfl, [.star, .star], .product (.param 0) (.product (.bound 1) (.bound 0))⟩
private def args (_ : Fin 1) := Ty.bound 0
private def sig := Payloads.instanceType (tables ()) args
private def payload := Payloads.payload (tables ()) args
private def bodies := Payloads.bodies tables base
private def context := [Ty.all .star (payload.scheme sig),
  Ty.all .star (.binary .arrow sig (view payload))]
private def linkedSlots := Expr.cons (delay (makeBox 2)) (Expr.cons (delay Primitive.unit) Expr.var)

private theorem provided : Bindings pick base bodies context linkedSlots := by
  obtain ⟨mk, get⟩ := Payloads.exports tables () args base
  exact .prepend (.prepend (.external []) (.generalize _ get)) (.generalize _ mk)

private def atom (i : Nat) := if i = 0 then some (Kind.constructor .star) else none
private def witness (swap : Bool) : Ty × Ty :=
  let u := pair .unit .unit
  if swap then (u, .unit) else (.unit, u)
private def client (swapMk swapGet : Bool) : Entry :=
  let (x, y) := witness swapMk
  let field := if swapGet then pair (.bound 0) (.bound 1) else pair (.bound 1) (.bound 0)
  let mk := Term.tapp (.tapp (.tapp (.var 1) .unit) x) y
  let v := Term.app mk (.pair (.var 0) (.pair .unit (.pair .unit .unit)))
  let get := Term.tapp (.app (.tapp (.var 2) .unit) v) .unit
  let handle := Term.tlam .star (.tlam .star (.lam (pair .unit field) (.var 1)))
  ⟨.binary .arrow .unit .unit, .lam .unit (.app get handle)⟩

example : accepts atom context [client true false] = false := by decide +kernel
example : accepts atom context [client false true] = false := by decide +kernel

theorem terminates : Acc (fun u v => CoreStep v u) (link linkedSlots [client false false] 0) := by
  apply Linkage.package bodies covered _ provided (k := atom) _ (t := .binary .arrow .unit .unit) rfl
  · intro m; cases m; decide +kernel
  · decide +kernel

#print axioms terminates

theorem unfoldClient :
    Acc (fun u v => Unfolding.Reduce
      (Unfolding.definitions (Unfolding.imports linkedSlots) [client false false]) v u)
      (erase (.app (.var 0) .unit)) := by
  apply Unfolding.package bodies covered _ provided (k := atom) _ (t := .unit)
  · decide +kernel
  · intro m; cases m; decide +kernel
  · decide +kernel

#print axioms Unfolding.simulate
#print axioms Unfolding.expansion_ok
#print axioms Unfolding.use
#print axioms Unfolding.initial
#print axioms Unfolding.package
#print axioms unfoldClient

def compare (root : System.FilePath) (label : String) (swapMk swapGet : Bool) : IO Unit := do
  let dir := root / ("linkage-" ++ label)
  if ← dir.pathExists then throw (IO.userError s!"duplicate linkage case {label}")
  IO.FS.createDirAll (dir / "src")
  let (x, y) := witness swapMk
  let ts := "[" ++ Source.typeIn [] x ++ "][" ++ Source.typeIn [] y ++ "]"
  let order := if swapGet then "Y & X" else "X & Y"
  let src := "mod api;\nimport __intrinsics__;\n" ++
    "type { Box[A] <X> <Y>: A & X & Y { pub mk; pub get } }\n" ++
    "pub fn open(x: .) -> . {\n" ++
    "  Box.get[.](Box.mk[.]" ++ ts ++ "(__pair__[.][. & (. & .)](x,\n" ++
    "    __pair__[.][. & .]((), __pair__[.][.]((), ())))))[.](.[X][Y](_p: . & " ++
    order ++ ") -> . { x })\n}\n"
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
  IO.FS.writeFile (dir / "src" / "api.kio") src
  let ok := accepts atom context [client swapMk swapGet]
  IO.FS.writeFile (dir / "expected.exit") (if ok then "0\n" else "14\n")
  unless ok do IO.FS.writeFile (dir / "expected.diagnostic") "type mismatch\n"

end Vault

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

private def sample (root : System.FilePath) (label : String) (ds : List Entry)
    (imports : List (String × Ty) := []) : IO Unit := do
  let dir := root / ("declarations-" ++ label)
  if ← dir.pathExists then throw (IO.userError s!"duplicate declaration case {label}")
  IO.FS.createDirAll (dir / "src")
  let mut names := imports.map Prod.fst
  let mut text := "mod api;\nimport __intrinsics__;\n"
  for d in ds do
    text := text ++ renderEntry names d ++ "\n"
    names := ("f" ++ toString names.length) :: names
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
  IO.FS.writeFile (dir / "src" / "api.kio") text
  let ok := accepts (fun _ => none) (imports.map Prod.snd) ds
  IO.FS.writeFile (dir / "expected.exit") (if ok then "0\n" else "14\n")
  unless ok do IO.FS.writeFile (dir / "expected.diagnostic") "type mismatch\n"

private def nominalCase (root : System.FilePath) (label source : String) (ok : Bool) : IO Unit := do
  let dir := root / ("component-" ++ label)
  if ← dir.pathExists then throw (IO.userError s!"duplicate component case {label}")
  IO.FS.createDirAll (dir / "src")
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { api }\n"
  IO.FS.writeFile (dir / "src" / "api.kio") ("mod api;\n" ++ source ++ "\n")
  IO.FS.writeFile (dir / "expected.exit") (if ok then "0\n" else "16\n")
  unless ok do IO.FS.writeFile (dir / "expected.diagnostic") "strictly positive position\n"

def main (args : List String) : IO Unit := do
  let [root] := args | throw (IO.userError "expected a case directory")
  Dictionary.compare root "pack" false false
  Dictionary.compare root "swap" true false
  Dictionary.compare root "drop" false true
  Dictionary.checkHidden root "original" "A" "A"
  Dictionary.checkHidden root "capture-head" "X" "A"
  Dictionary.checkHidden root "capture-tail" "A" "X"
  Vault.compare root "opened" false false
  Vault.compare root "wrong-mk" true false
  Vault.compare root "wrong-get" false true
  sample root "saved" [Saved.client false] Saved.imports
  sample root "swapped" [Saved.client true] Saved.imports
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
