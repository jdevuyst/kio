import KioPrime.Growth
import KioPrime.Components
import KioPrime.Payloads

open Kio.Prime Kio.Prime.Normalization Kio.Prime.Normalization.Declarations
open Modules

#print axioms origin
#print axioms covered
#print axioms accepted
#print axioms layout
#print axioms shift_import
#print axioms shift_local
#print axioms sameBody
#print axioms assembled
#print axioms normalizes
#print axioms confined
#print axioms fresh
#print axioms shared
#print axioms projected
#print axioms client
#print axioms block
#print axioms chain
#print axioms extension
#print axioms Components.unchanged
#print axioms Components.start
#print axioms Components.preserve
#print axioms Components.supply
#print axioms Components.step
#print axioms Components.client
#print axioms Payloads.agrees
#print axioms Payloads.signature
#print axioms Payloads.describes
#print axioms Payloads.exports

namespace TwoComponents

open Components Component Linkage

private abbrev ar (_ : Unit) := 0
private def number : Numbering ar := fun _ j => Fin.elim0 j
private theorem noFields : covers number [] := fun _ j => Fin.elim0 j
private def atSlot (n i : Nat) := if i = n then some () else none
private def base : Env := fun _ => trivial
private def firstTable : Payloads.Table ar (atSlot 0) :=
  fun _ => ⟨0, rfl, [], .arrow .unit .unit⟩
private def secondTable : Payloads.Table ar (atSlot 1) :=
  fun _ => ⟨1, rfl, [], .external 0 rfl⟩
private def innerBox := Payloads.bodies firstTable base
private def field := Ty.binary .arrow .unit .unit
private def outerBox (a : Env) := Payloads.bodies secondTable a
private def signature0 := Ty.binary .arrow field (.atom 0)
private def signature1 := Ty.binary .arrow (.atom 0) (.atom 1)
private def ctx : Layout := [(3,signature1), (2,signature0)]
private def slots := Expr.cons Primitive.unit (Expr.cons Primitive.unit Expr.var)
private def program := Term.app (.var 0) (.app (.var 1) (.lam .unit (.var 0)))
private def atom (i : Nat) := if i < 2 then some Kind.star else none

theorem nested :
    Acc (fun u v => Unfolding.Reduce (Unfolding.imports slots) v u)
      (erase (program.renameValue (locate ctx ctx))) := by
  let first := add (fun _ => False) (atSlot 0)
  let second := add first (atSlot 1)
  have d := (Payloads.exports firstTable () Fin.elim0 base).1
  have one : Supply (atSlot 0) base innerBox first [] .var
      [signature0] (Expr.cons Primitive.unit .var) := by
    refine .give .empty ?_ d
    exact ⟨⟨True.intro, True.intro⟩, .inr ⟨(),rfl⟩⟩
  obtain ⟨a,_,ready⟩ := step (start _ base []) (fun _ h => h.elim) innerBox noFields
    (by intro m; cases m; rfl) one
  have d' := (Payloads.exports secondTable () Fin.elim0 a).1
  have two : Supply (atSlot 1) a (outerBox a) second [signature0]
      (Expr.cons Primitive.unit .var) (types ctx) slots := by
    refine .give .empty ?_ d'
    exact ⟨.inl (.inr ⟨(),rfl⟩), .inr ⟨(),rfl⟩⟩
  have sep : ∀ i, first i → atSlot 1 i = none := by
    simp [first, add, atSlot]
  obtain ⟨_,_,all⟩ := step ready sep (outerBox a) noFields (by intro m; cases m; rfl) two
  exact Components.client (ys := ctx) (needs := ctx) (us := []) (k := atom)
    (t := .atom 1) (e := program) all .done (fun _ h => h) (by decide +kernel)

#print axioms nested

def probe (root : System.FilePath) (skip : Bool) : IO Unit := do
  let dir := root / (if skip then "components-missing" else "components-wrapped")
  IO.FS.createDirAll dir
  let identity := ".(x: .) -> . { x }"
  let arg := if skip then identity else "Inner.mk(" ++ identity ++ ")"
  let term := if skip then Term.app (.var 0) (.lam .unit (.var 0)) else program
  let accepted := infer atom [] (types ctx) term == some (.atom 1)
  IO.FS.writeFile (dir / "client.kio")
    ("mod client;\npub type { Inner: . -> . { pub mk; pub get } }\n" ++
     "pub type { Outer: Inner { pub mk; pub get } }\n" ++
     "pub fn nested() -> Outer { Outer.mk(" ++ arg ++ ") }\n")
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { client }\nbuild { cache (); }\n"
  IO.FS.writeFile (dir / "expected.exit") (if accepted then "0\n" else "14\n")
  if accepted then
    IO.FS.writeFile (dir / "expected.equiv")
      "equiv same() { Inner.get(Outer.get(nested()))(()); () }\n"
  else
    IO.FS.writeFile (dir / "expected.diagnostic") "Inner\n"

end TwoComponents

private def signature : Ty :=
  .all .star (.binary .arrow (.bound 0) (.binary .arrow (.bound 0) (.bound 0)))

private def provider (n : Nat) (grow : Bool) : UnitPlan :=
  let pick : Term := .tlam .star (.lam (.bound 0) (.lam (.bound 0) (.var n)))
  let extra : Entry := ⟨.binary .arrow .unit .unit, .lam .unit (.var 0)⟩
  ⟨[], [(n, ⟨signature, pick⟩)] ++ if grow then [(2+n, extra)] else []⟩

private def consumer (reverse : Bool) (slot : Nat) : UnitPlan :=
  let keys := if reverse then [1,0] else [0,1]
  let pick := Term.app (.tapp (.var (slot+1)) (.bound 0)) (.var 0)
  let body := Term.letE pick (.lam (.bound 0) (.app (.var 1) (.var 0)))
  ⟨keys.map fun n => (n, signature), [(4, ⟨signature, .tlam .star (.lam (.bound 0) body)⟩)]⟩

private def cases (root : System.FilePath) (grow reverse : Bool) (slot : Nat) : IO Unit := do
  let dir := root / s!"modules-{grow}-{reverse}-{slot}"
  IO.FS.createDirAll dir
  let plan := [provider 0 grow, provider 1 grow, consumer reverse slot]
  let entries := assemble [] plan
  unless accepts (fun _ => none) [] entries do throw (IO.userError "ill-typed assembly")
  let some d := entries.getLast? | throw (IO.userError "missing client")
  let .tlam _ (.lam _ (.letE (.app (.tapp (.var (i+1)) _) _) _)) := d.body
    | throw (IO.userError "captured the wrong slot")
  let some impl := entries.reverse[i+1]? | throw (IO.userError "unknown import")
  let .tlam _ (.lam _ (.lam _ (.var chosen))) := impl.body
    | throw (IO.userError "unexpected definition")
  let expected := if chosen == 1 then "x" else "y"
  let names := if reverse then ["left","right"] else ["right","left"]
  for (name, x, y, returned) in [("left","x","_y","x"), ("right","_x","y","y")] do
    let extra := if grow then "pub fn pick(x: .) -> . { x }\n" else ""
    IO.FS.writeFile (dir / (name ++ ".kio")) ("mod " ++ name ++ ";\npub fn choose[A](" ++
      x ++ ": A) -> A -> A { .(" ++ y ++ ": A) -> A { " ++ returned ++ " } }\n" ++ extra)
  let imports := names.zipIdx.map fun (name, j) =>
    if j == 0 then "import " ++ name ++ " as m;\n" else
      "import " ++ name ++ " { fn choose as f }\n"
  let fnName := if slot == 0 then "m.choose" else "f"
  IO.FS.writeFile (dir / "client.kio") ("mod client;\n" ++ String.join imports ++
    "pub fn pick[A](x: A) -> A -> A { let g = " ++ fnName ++
    "[A](x); .(y: A) -> A { g(y) } }\n")
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { client }\nbuild { cache (); }\n"
  IO.FS.writeFile (dir / "expected.exit") "0\n"
  IO.FS.writeFile (dir / "expected.equiv")
    ("host type T;\nequiv same(x: T, y: T) { pick[T](x)(y); " ++ expected ++ " }\n")

def main (args : List String) : IO Unit := do
  let [root] := args | throw (IO.userError "expected sample directory")
  for skip in [false,true] do TwoComponents.probe root skip
  for grow in [false,true] do
    for reverse in [false,true] do
      for slot in [:2] do
        cases root grow reverse slot
