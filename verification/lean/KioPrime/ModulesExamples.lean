import KioPrime.Providers
import KioPrime.Installation

open Kio.Prime Kio.Prime.Normalization Kio.Prime.Normalization.Declarations
open Modules

#print axioms preservedImports
#print axioms slotAt
#print axioms retained
#print axioms importedSubset
#print axioms Providers.published
#print axioms Providers.grows
#print axioms Providers.supplied
#print axioms Providers.delivered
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
#print axioms external
#print axioms client
#print axioms block
#print axioms chain
#print axioms extension
#print axioms consumerExtension
#print axioms chainExtension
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

#print axioms Installation.block
#print axioms Installation.shapeIndependent
#print axioms Installation.fixed
#print axioms Installation.ready
#print axioms Installation.normalizes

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

open Installation (Request Resolved port install)

private def pairFor (n : Nat) : List (Request ar) :=
  [⟨n, (), Fin.elim0, .construct⟩, ⟨n+1, (), Fin.elim0, .project⟩]

private def innerPorts := (pairFor 2).map (port firstTable)
private def both := (pairFor 4).map (port secondTable) ++ innerPorts
private def installed := install secondTable (pairFor 4) (install firstTable (pairFor 2) Expr.var)
private def nestedCall : Term :=
  .app (.app (.var 3) (.app (.var 1)
    (.app (.var 0) (.app (.var 2) (.lam .unit (.var 0)))))) .unit

theorem recovered :
    Acc (fun u v => Unfolding.Reduce (Unfolding.imports installed) v u)
      (erase (nestedCall.renameValue (locate both both))) := by
  let first := add (fun _ => False) (atSlot 0)
  let second := add first (atSlot 1)
  have firstBlock : Resolved first innerPorts (install firstTable (pairFor 2) Expr.var) := by
    refine .group firstTable (pairFor 2) (.external (fun _ => False) [])
      (fun _ h => h.elim) noFields (by intro m; cases m; rfl) ?_
    intro r h
    simp [pairFor] at h
    rcases h with rfl | rfl
    · exact ⟨⟨True.intro, True.intro⟩, .inr ⟨(),rfl⟩⟩
    · exact ⟨.inr ⟨(),rfl⟩, True.intro, True.intro⟩
  have all : Resolved second both installed := by
    refine .group secondTable (pairFor 4) firstBlock ?_ noFields
      (by intro m; cases m; rfl) ?_
    · simp [first, add, Fresh, atSlot]
    intro r h
    simp [pairFor] at h
    rcases h with rfl | rfl
    · exact ⟨.inl (.inr ⟨(),rfl⟩), .inr ⟨(),rfl⟩⟩
    · exact ⟨.inr ⟨(),rfl⟩, .inl (.inr ⟨(),rfl⟩)⟩
  exact Installation.normalizes (needs := both) (us := []) (k := atom)
    (t := .unit) (e := nestedCall) all .done (fun _ h => h) (by decide +kernel)

#print axioms recovered

private def exposeTwice (f x : Expr) : Expr :=
  .app (.app (.var 3) (.app (.var 1) (.app (.var 0) (.app (.var 2) f)))) x

theorem originalCall (f x : Expr) :
    Execution.Steps (Unfolding.Reduce (Unfolding.imports installed))
      (exposeTwice f x) (.app f x) := by
  have atKey (i : Nat) (h : i < 4) :
      Unfolding.Reduce (Unfolding.imports installed) (.var i) Primitive.unit := by
    apply Unfolding.Reduce.lookup
    match i with
    | 0 | 1 | 2 | 3 => rfl
    | i+4 => omega
  unfold exposeTwice
  exact .next (.left (.left (atKey 3 (by decide))))
    (.next (.left (.right (.left (atKey 1 (by decide)))))
    (.next (.left (.right (.right (.left (atKey 0 (by decide))))))
    (.next (.left (.right (.right (.right (.left (atKey 2 (by decide)))))))
    (.next (.left (.right (.core .direct))) (.next (.left (.core .direct)) .done)))))

theorem returnsUnit :
    Execution.Steps (Unfolding.Reduce (Unfolding.imports installed))
      (erase (nestedCall.renameValue (locate both both))) (erase .unit) := by
  have run := originalCall Primitive.unit Primitive.unit
  have finish {a b : Expr} (h : Execution.Steps (Unfolding.Reduce (Unfolding.imports installed)) a b)
      (beta : CoreStep b Primitive.unit) :
      Execution.Steps (Unfolding.Reduce (Unfolding.imports installed)) a Primitive.unit := by
    induction h with
    | done => exact .next (.core beta) .done
    | next step _ ih => exact .next step (ih beta)
  exact finish run (CoreStep.beta (b := .var 0))

#print axioms originalCall
#print axioms returnsUnit

def probe (root : System.FilePath) (skip : Bool) : IO Unit := do
  let dir := root / (if skip then "components-missing" else "components-wrapped")
  IO.FS.createDirAll (dir / "src")
  let identity := ".(x: .) -> . { x }"
  let arg := if skip then identity else "Inner.mk(" ++ identity ++ ")"
  let term := if skip then Term.app (.var 0) (.lam .unit (.var 0)) else program
  let accepted := infer atom [] (types ctx) term == some (.atom 1)
  IO.FS.writeFile (dir / "src" / "client.kio")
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

def forwarded (root : System.FilePath) : IO Unit := do
  let dir := root / "components-forwarded"
  IO.FS.createDirAll (dir / "src")
  IO.FS.writeFile (dir / "src" / "client.kio")
    ("mod client;\nhost type T;\n" ++
     "pub type { Inner: T -> T { pub mk; pub get } }\n" ++
     "pub type { Outer: Inner { pub mk; pub get } }\n" ++
     "pub fn nested(f: T -> T) -> Outer { Outer.mk(Inner.mk(f)) }\n")
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { client }\nbuild { cache (); }\n"
  IO.FS.writeFile (dir / "expected.exit") "0\n"
  IO.FS.writeFile (dir / "expected.equiv")
    ("equiv same(f: T -> T, g: T -> T, x: T, y: T) { " ++
     "Inner.get(Outer.get(nested(f)))(x); f(x) }\n")

end TwoComponents

private def signature : Ty :=
  .all .star (.binary .arrow (.bound 0) (.binary .arrow (.bound 0) (.bound 0)))

private def providers (grow : Bool) (wanted : Nat) : List Providers.Row :=
  let pick (answer : Nat) : Term := .tlam .star (.lam (.bound 0) (.lam (.bound 0) (.var answer)))
  let pair (key : Nat) : List Providers.Row :=
    [⟨([key], 0), ⟨.all, key, 0, false⟩, pick key⟩] ++
    if grow then [⟨([key], 2), ⟨.all, 2+key, 1, false⟩, .lam .unit (.var 0)⟩] else []
  pair 0 ++ pair 1 ++ [⟨([5], 1), ⟨.all, 5, 0, false⟩, pick (1-wanted)⟩]

private def decode (code : Nat) : Ty :=
  if code == 0 then signature else .binary .arrow .unit .unit

private def layoutOf (rows : List Providers.Row) (reverse widen : Bool) : Option Layout := do
  let (q, f) := if reverse then (1, 0) else (0, 1)
  let header : Header.Header := [(0, .qualifier [q]), (1, .item [f] 0), (3, .localItem 0)]
  let sites : List Site := [(fun _ => none, .member 0 0), (fun _ => none, .bare 1)]
  let env := if widen then (2, .item [5] 1) :: header else header
  let visible := if widen then (fun _ => none, Header.Use.bare 2) :: sites else sites
  guard (Header.admit env)
  importSlots decode (Providers.world rows) env [4] visible

-- Two imports can share a declaration. Shadowing the bare use or
-- requesting an absent member must prevent constructing this layout.
example :
    let env : Header.Header := [(0, .qualifier [0]), (1, .item [0] 0)]
    let slots := importSlots decode (Providers.world (providers true 0)) env [4]
    let q : Site := (fun _ => none, .member 0 0)
    slots [q, (fun _ => none, .bare 1)] = some [(0, signature), (0, signature)] ∧
    slots [q, (fun _ => some 0, .bare 1)] = none ∧
    slots [q, (fun _ => none, .member 0 1)] = none :=
  ⟨rfl, rfl, rfl⟩

private def consumer (old inputs : Layout) (slot : Nat) (widen : Bool) : UnitPlan :=
  let pick := Term.app (.tapp (.var (slot+1)) (.bound 0)) (.var 0)
  let body := Term.letE pick (.lam (.bound 0) (.app (.var 1) (.var 0)))
  let term := Term.tlam .star (.lam (.bound 0) body)
  let final := if widen then Modules.widen old inputs term else term
  ⟨inputs, [(4, ⟨signature, final⟩)]⟩

private def cases (root : System.FilePath) (grow reverse widen : Bool) (slot : Nat) : IO Unit := do
  let dir := root / s!"modules-{grow}-{reverse}-{widen}-{slot}"
  IO.FS.createDirAll (dir / "src")
  let keys := if reverse then [1,0] else [0,1]
  let some wanted := keys[slot]? | throw (IO.userError "unknown selector")
  let rows := providers grow wanted
  let some old := layoutOf (providers false wanted) reverse false | throw (IO.userError "unresolved original import")
  let some inputs := layoutOf rows reverse widen | throw (IO.userError "unresolved import")
  let expectedKeys := if widen then 5 :: keys else keys
  unless inputs == expectedKeys.map (fun n => (n, signature)) do
    throw (IO.userError "header selected the wrong declaration")
  let plan := [Providers.block decode rows, consumer old inputs slot widen]
  let entries := assemble [] plan
  unless accepts (fun _ => none) [] entries do throw (IO.userError "ill-typed assembly")
  let some d := entries.getLast? | throw (IO.userError "missing client")
  let .tlam _ (.lam _ (.letE (.app (.tapp (.var (i+1)) _) _) _)) := d.body
    | throw (IO.userError "captured the wrong slot")
  let some impl := entries.reverse[i+1]? | throw (IO.userError "unknown import")
  let .tlam _ (.lam _ (.lam _ (.var chosen))) := impl.body
    | throw (IO.userError "unexpected definition")
  unless chosen == wanted do throw (IO.userError "selected a different provider")
  let expected := if chosen == 1 then "x" else "y"
  let names := if reverse then ["left","right"] else ["right","left"]
  -- The third provider exists before and after the import addition.
  -- It has the same signature but returns the other argument.
  for (name, first) in [("left",true), ("right",false), ("further",wanted == 0)] do
    let (x, y, returned) := if first then ("x","_y","x") else ("_x","y","y")
    let member := if name == "further" then "more" else "choose"
    let extra := if grow && name != "further" then "pub fn pick(x: .) -> . { x }\n" else ""
    IO.FS.writeFile (dir / "src" / (name ++ ".kio")) ("mod " ++ name ++ ";\npub fn " ++ member ++ "[A](" ++
      x ++ ": A) -> A -> A { .(" ++ y ++ ": A) -> A { " ++ returned ++ " } }\n" ++ extra)
  let added := if widen then "import further { fn more }\n" else ""
  let imports := names.zipIdx.map fun (name, j) =>
    if j == 0 then "import " ++ name ++ " as m;\n" else
      "import " ++ name ++ " { fn choose as f }\n"
  let fnName := if slot == 0 then "m.choose" else "f"
  IO.FS.writeFile (dir / "src" / "client.kio") ("mod client;\n" ++ added ++ String.join imports ++
    "pub fn pick[A](x: A) -> A -> A { let g = " ++ fnName ++
    "[A](x); .(y: A) -> A { g(y) } }\n")
  IO.FS.writeFile (dir / "probe.pkg.kio") "pkg probe;\nbridge { client }\nbuild { cache (); }\n"
  IO.FS.writeFile (dir / "expected.exit") "0\n"
  IO.FS.writeFile (dir / "expected.equiv")
    ("host type T;\nequiv same(x: T, y: T) { pick[T](x)(y); " ++ expected ++ " }\n")

def main (args : List String) : IO Unit := do
  let [root] := args | throw (IO.userError "expected sample directory")
  TwoComponents.forwarded root
  for skip in [false,true] do TwoComponents.probe root skip
  for grow in [false,true] do
    for reverse in [false,true] do
      for widen in [false,true] do
        for slot in [:2] do
          cases root grow reverse widen slot
