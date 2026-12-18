import KioSurface.BackendNominal

open Kio.Prime.Header Kio.Backend.Typed.Nominal

#print axioms exactSurface
#print axioms stable
#print axioms Kio.Prime.AliasMembers.growth
#print axioms Kio.Prime.AliasMembers.resolve
#print axioms Kio.Prime.AliasMembers.indexed
#print axioms Kio.Prime.AliasMembers.preserved
#print axioms Kio.Prime.AliasMembers.survives
#print axioms Kio.Prime.AliasMembers.Scope.identity
#print axioms Kio.Prime.AliasMembers.Scope.lookup
#print axioms Kio.Prime.AliasMembers.Scope.localTarget
#print axioms Kio.Prime.AliasMembers.Scope.retained
#print axioms Kio.Prime.AliasMembers.Scope.exactEdge
#print axioms Kio.Prime.AliasMembers.Scope.extend
#print axioms terminalSurface
#print axioms sameOwner
#print axioms confinement
#print axioms supports
#print axioms client
#print axioms privateConstructor
#print axioms privateProjector
#print axioms noFabrication
#print axioms noProjection
#print axioms cannotBuild
#print axioms cannotRead
#print axioms roundTripResult
#print axioms sameWitness

private def choices : List (String × Visibility) :=
  [("public", .all), ("scoped", .only [0]), ("private", .hidden)]

namespace Members
open Kio.Prime Kio.Prime.AliasMembers

-- Same terminal spelling in different modules and two types in one module.
-- The fourth possible target is absent. Every other node is either a
-- nominal or an alias with one of two ordered kind vectors.
private def keys : List Key := [([0],0), ([1],0), ([0],1)]
private def key (i : Nat) : Key := ([i % 2],i / 2)
private def node (i : Nat) : Node :=
  let ks := if i % 2 = 0 then [Kind.star,.constructor .star] else [.constructor .star,.star]
  if i < 2 then .nominal ks else .alias (key ((i - 2) / 2)) ks

private def target (memo : Memo) (k : Key) : String :=
  match memo k with
  | none => "-"
  | some none => "miss"
  | some (some (([p],i), _)) => toString (i * 2 + p)
  | _ => "invalid"

def tables (path : System.FilePath) : IO Unit :=
  IO.FS.withFile path .write fun out => do
    for i in [:10] do
      for j in [:10] do
        for k in [:10] do
          let rows := keys.zip ([i,j,k].map node)
          let w := fun q => (rows.find? (·.1 == q)).map Prod.snd
          let answers := populate w keys (fun _ => none) keys
          let results := String.intercalate " " (keys.map (target answers))
          out.putStrLn s!"{i} {j} {k} {results}"

open Scope in
private def routes : List (String × Context × Head) :=
  [("local", ⟨[(2,.localItem 0)],[2]⟩, .bare 2),
   ("import", ⟨[(2,.item [1] 2)],[]⟩, .bare 2),
   ("rename", ⟨[(3,.item [1] 2)],[]⟩, .bare 3),
   ("qualify", ⟨[(4,.qualifier [1])],[]⟩, .qualified 4 [] 2)]

open Scope in
def arguments (path : System.FilePath) : IO Unit := do
  let options : List (String × Arg) :=
    [("A",.bare 0),("B",.bare 1),(".",.other),("A & B",.other)]
  IO.FS.withFile path .write fun out => do
    for (label,env,h) in routes do
      for (a,firstArg) in options do
        for (b,secondArg) in options do
          let decl := Definition.alias [(0,.star),(1,.star)] h [firstArg,secondArg]
          let outcome := match Scope.node env [0] decl with
            | some (.alias ([0],2) [.star,.star]) => "local"
            | some (.alias ([1],2) [.star,.star]) => "origin"
            | none => "reject"
            | _ => "invalid"
          out.putStrLn s!"{label}\t{a}\t{b}\t{outcome}"

end Members

def main (args : List String) : IO Unit := do
  let [path, members, arguments] := args | throw (IO.userError "expected surface, alias and argument table paths")
  Members.tables members
  Members.arguments arguments
  IO.FS.withFile path .write fun stream => do
    for bridge in [true, false] do
      for (o, outer) in choices do
        for (c, ctor) in choices do
          for (p, proj) in choices do
            let s := select bridge ⟨outer, ctor, proj⟩
            stream.putStrLn s!"{bridge} {o} {c} {p} {s.isSome} {constructor s} {projector s} {payload s}"
