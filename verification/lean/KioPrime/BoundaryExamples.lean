import KioPrime.Opening
import KioPrime.Source

open Kio.Prime

-- Specialize a polymorphic host function and wait for its reply before
-- binding the second component of a pair.
private def idTy := Ty.all .star (.binary .arrow (.bound 0) (.bound 0))
private def externalCall := Term.app (.tapp (.var 0) .unit) .unit
private def waiting (e : Term) := Term.letE (.pair .unit e) (.var 0)

example : Host.Call externalCall := .invoke (.specialize .item) .unit

example : HasType (fun _ => none) [] [idTy] (waiting .unit) (.binary .product .unit .unit) := by
  exact Host.resume (c := waiting) (f := .tapp (.var 0) .unit) (x := .unit) (a := .unit)
    (.rhs (.pairRight .unit .hole)) (infer_sound _ rfl) (infer_sound _ rfl) .unit

-- The outer witness is the payload type. The inner witness is distinct.
-- The payload's original slot must pass under the new continuation slot.
private def hidden := Nominal.Payload.bind .star (.bind .star (.body (.bound 1)))
example : Nominal.Opens (fun _ => none) [] hidden [.unit, .bottom] .unit :=
  .supply .unit (.supply .bottom .done)
example : infer (fun _ => none) [] [.unit]
    (Nominal.expose hidden [.unit, .bottom] (.var 0)) = some (Nominal.answer hidden) := rfl

-- The inner call supplies a pair to the outer host operation. Only the
-- second reply has the result type of the entire expression.
private def product := Ty.binary .product .unit .unit
-- Box[A] <X> <Y> carries A & X & Y & X. The two occurrences of X
-- have to agree even though the public result mentions neither X nor Y.
private def box := Ty.binary .apply (.atom 0)
private def fields (a x y last : Ty) := Ty.binary .product a
  (.binary .product x (.binary .product y last))
private def layout (a : Ty) (flip : Bool) :=
  if flip then fields a (.bound 0) (.bound 1) (.bound 0)
  else fields a (.bound 1) (.bound 0) (.bound 1)
private def packet (a : Ty) (flip : Bool) := Nominal.Payload.bind .star (.bind .star (.body (layout a flip)))
private def scheme (flip : Bool) := Ty.all .star ((packet (.bound 2) flip).scheme (box (.bound 0)))
private def actual := Term.pair .unit (.pair (.pair .unit .unit) (.pair .unit (.pair .unit .unit)))
private def ctor (args : List Ty) := Nominal.applyTypes (.var 0) args
private def kinds : AtomKinds := fun | 0 => some (.constructor .star) | _ => none

example :
    let check := fun args => infer kinds [] [scheme false] (.app (ctor args) actual)
    kindOf kinds [] (scheme false) = some .star ∧
    check [.unit, product, .unit] = some (box .unit) ∧
    check [.unit, product] = none ∧
    check [.unit, product, .unit, .unit] = none ∧
    check [.unit, .unit, product] = none ∧
    check [.unit, .atom 0, .unit] = none :=
  ⟨rfl,rfl,rfl,rfl,rfl,rfl⟩

example :
    let spine := [Ty.unit, product, .unit]
    Nominal.recover spine (packet .unit false).count = [product, .unit] := by
  have head : HasType kinds [] [scheme false] (ctor [.unit]) ((packet .unit false).scheme (box .unit)) :=
    infer_sound _ rfl
  exact (Nominal.constructorSuffix (spine := [.unit,product,.unit]) (v := actual)
    (n := 1) head rfl).2.1

-- No type application is lost when a saved prefix is resumed.
example :
    let make := ctor [.unit, product]
    Nominal.collect make 3 2 = none ∧
    Nominal.collect (.tapp make .unit) 3 2 = some [product, .unit] ∧
    Nominal.collect (.tapp (.tapp make .unit) product) 3 2 = none :=
  ⟨rfl, rfl, rfl⟩

open Normalization.Modules in
example :
    let op := Ty.binary .arrow .unit .unit
    let ports : Layout := [(10,op)]
    let u : UnitPlan := ⟨ports, [(11,⟨op,.lam .unit (.var 0)⟩), (12,⟨op,.var 1⟩)]⟩
    let call := Term.app (.var 0) .unit
    let e := Host.linked ports [u] [(11,op)] call
    (∃ v, Execution.Steps Execution.CBV e v ∧ PureValue v ∧ HasType (fun _ => none) [] [] v .unit) ∧
      Host.localOnly 0 (Host.linked ports [u] [(12,op)] call) = false := by
  intro op ports u call e
  exact ⟨Host.localResult (ys := ports) (needs := [(11,op)]) (us := [u]) (e := call)
    (.next (by exact List.Subset.refl _) rfl .done) (by decide) rfl rfl, rfl⟩

private def operations := [Ty.binary .arrow product .unit, Ty.binary .arrow .unit product]

example : Execution.Steps (Host.Exchange (fun _ => none) operations)
    (.app (.var 0) (.app (.var 1) .unit)) .unit := by
  refine .next (.answer (c := fun v => .app (.var 0) v) (a := .unit) (b := product)
    (.argument (.supplied .item) .hole) .item .unit (.var rfl)
    (.pair .unit .unit) (.pair .unit .unit)) ?_
  exact .next (.answer (c := fun t => t) (a := product) (b := .unit)
    .hole .item (.pair .unit .unit) (.var rfl) .unit .unit) .done

example : Host.Responses (fun _ => none) operations
    [(.var 1, .unit), (.var 0, .pair .unit .unit)] [.pair .unit .unit, .unit] :=
  ⟨[product, .unit], rfl, rfl⟩

-- The reply to the inner call has the input type of the outer call.
-- It cannot be replaced by the result of the entire computation.
example : ¬ Host.Responses (fun _ => none) operations
    [(.var 1, .unit), (.var 0, .pair .unit .unit)] [.unit, .pair .unit .unit] := by
  intro h
  obtain ⟨f, x, _, found, fn, reply⟩ := h.pair (i := 0) (r := .unit) rfl
  simp only [List.getElem?_cons_zero, Option.some.injEq, Prod.mk.injEq] at found
  obtain ⟨rfl, rfl⟩ := found
  have wrong := (infer_complete fn).trans (infer_complete reply).symm
  change some (Ty.binary .product .unit .unit) = some Ty.unit at wrong
  contradiction

-- Equal failures of inference do not constitute agreement at a type.
example : ¬ Host.Responses (fun _ => none) [] [(.unit, .unit)] [.var 0] := by
  intro h
  obtain ⟨_, _, _, _, _, bad⟩ := h.pair (i := 0) (r := .var 0) rfl
  cases bad with
  | var missing => contradiction

example : Execution.Steps Host.Local
    (waiting (Nominal.invoke hidden [.unit, .bottom] (.var 1) .unit (.var 0)))
    (waiting (.app (.tapp (.tapp (.var 0) .unit) .bottom) (.var 1))) :=
  Nominal.opensExactly (p := hidden) (a := .unit) (us := [.unit, .bottom]) (v := .var 1)
    (c := waiting) (.rhs (.pairRight .unit .hole)) (.supplied .item)

#print axioms Nominal.Opens.length
#print axioms Nominal.Opens.ofApplied
#print axioms Nominal.construction
#print axioms Nominal.witnesses
#print axioms Nominal.constructorSuffix
#print axioms Nominal.peelApplied
#print axioms Nominal.reassemble
#print axioms Nominal.collectAt
#print axioms Nominal.collected
#print axioms Nominal.opensExactly
#print axioms Nominal.receive
-- Two declarations with the same signature. The second refers to the
-- first, which selects the second external operation.
example :
    let op := Ty.binary .arrow .unit .unit
    let ports : Normalization.Modules.Layout := [(10,op), (11,op)]
    let u : Normalization.Modules.UnitPlan :=
      ⟨ports, [(12,⟨op,.var 1⟩), (13,⟨op,.var 0⟩)]⟩
    Normalization.Modules.Admitted (fun _ => none) ports [u] ∧
    Host.linked ports [u] [(13,op)] (.app (.var 0) .unit) = .app (.var 1) .unit :=
  ⟨.next (fun _ h => h) rfl .done,rfl⟩

#print axioms Host.eraseLinked
#print axioms Host.freshClient
#print axioms Host.loaded
#print axioms Host.trim
#print axioms Host.localResult
#print axioms Host.maintained
#print axioms Host.segment
#print axioms Host.client
#print axioms Host.History.withhold
#print axioms Host.Responses.pair
#print axioms Host.Responses.count
#print axioms Host.record
#print axioms Host.boundary
#print axioms Host.hiddenReply
#print axioms Host.safety
#print axioms Host.resume
#print axioms Host.noBottomReply
#print axioms Nominal.Opens.specialize
#print axioms Nominal.projectPreserves
#print axioms Nominal.directPreserves

-- Check every complete assignment of the three rigid caller types to
-- the two hidden binders. A source prefix restricts the assignments.
private def constructors (file : System.FilePath) : IO Unit := do
  let names := ["Second", "First", "Tag"]
  let tag := Ty.bound 2
  let first := Ty.bound 1
  let second := Ty.bound 0
  let args := [tag,first,second]
  let render := fun ts : List Ty => String.join (ts.map fun t => "[" ++ Source.typeIn names t ++ "]")
  let prefixes := [[],[first],[second],[first,second],[second,first],[first,first],[first,second,first]]
  let mut rows := ""
  for flip in [false,true] do
    let decl := Source.typeIn ["Y","X","A"] (layout tag flip)
    for last in [first,second] do
      let value := fields tag first second last
      let accepted := (args.flatMap fun x => args.map fun y => [x,y]).filter fun hiddenArgs =>
        infer kinds [.star,.star,.star] [scheme flip,value]
          (.app (ctor (tag :: hiddenArgs)) (.var 1)) == some (box tag)
      for written in prefixes do
        let expected ← match accepted.filter (written.isPrefixOf ·) with
          | [] => pure "reject"
          | [us] => pure (render (tag :: us))
          | _ => throw (IO.userError "ambiguous witness assignment")
        rows := rows ++ String.intercalate "\t" [decl, Source.typeIn names value,
          render (tag :: written), expected] ++ "\n"
  IO.FS.writeFile file rows

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected a constructor comparison file")
  constructors file
