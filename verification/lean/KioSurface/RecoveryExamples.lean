import KioSurface.Recovery

open Kio.Backend Kio.Backend.Recovery Kio.Backend.Typed.Erasure

#print axioms exactCut
#print axioms wrapped
#print axioms boundary
#print axioms preserves
#print axioms order
#print axioms recovered
#print axioms accepted
#print axioms direct
#print axioms grouped
#print axioms complete
#print axioms exactly
#print axioms lexical
#print axioms local_capture

private def finalArg := Input.pair (.leaf 2) (.leaf 3)
private def packed := Input.wrap (.pair (.leaf 0) (.wrap (.pair (.leaf 1) finalArg)))
private def failing (i : Nat) : Run Nat Nat (Raw Unit) := fun s =>
  ⟨[i], s+1, if i = 1 then .error i else .ok .unit⟩

example : expose 2 packed = some (.leaf 0, [.leaf 1, finalArg]) := rfl
example : (recoveredCall failing 3 2 packed 0).trace = [0, 1] := rfl
example : (recoveredCall failing 3 2 packed 0).heap = 2 := rfl
example : (recoveredCall failing 3 2 packed 0).answer = .error 1 := rfl

private def hidden : Effects Nat Nat Unit := fun i s =>
  ⟨[i], s+1, .ok (.pair .unit (.pair (.host 4) (.host 5)))⟩

example : (recoveredCall hidden 3 2 (.leaf 7) 0).trace = [7] := rfl
example : (recoveredCall hidden 3 2 (.leaf 7) 0).answer =
    .ok (some [.unit, .host 4, .host 5]) := rfl

private def encode : Input → String
  | .leaf n => toString n
  | .wrap x => s!"w {encode x}"
  | .pair x y => s!"p {encode x} {encode y}"

private def encodeArg : Arg → String
  | .ty => "t"
  | .value x => encode x

private def shapes : List (String × Nat × Nat) := [
  ("__pair__", 2, 2), ("__fst__", 2, 1), ("__snd__", 2, 1),
  ("__left__", 2, 1), ("__right__", 2, 1), ("__either__", 3, 3),
  ("__if_then_else__", 2, 3), ("__and__", 1, 2), ("__or__", 1, 2),
  ("__absurd__", 0, 0), ("other", 0, 0)]

-- Every type/value order up to the longest recognized call plus one.
private def sequences : Nat → List (List Arg)
  | 0 => [[]]
  | n+1 => (sequences n).flatMap (fun xs => [.ty :: xs, .value (.leaf n) :: xs])

private def packets : List Input := Id.run do
  let mut ps := [packed, .wrap (.wrap packed), finalArg]
  for n in [0, 1, 2, 3, 4, 5, 6, 7] do
    let x := Input.leaf n
    ps := ps ++ [x, .wrap x, .pair finalArg x, .pair x finalArg,
                  .pair x (.pair finalArg (.wrap packed)), .wrap (.pair (.leaf 8) (.wrap x))]
  return ps

private def unqualified : Input → Option String
  | .leaf 20 => some "tail"
  | .leaf 21 => some "other"
  | _ => none

-- Two simple paths, a qualified path, a lambda and a computed handler.
private def ready : Input → Bool
  | .leaf 20 | .leaf 21 | .leaf 22 | .leaf 23 => true
  | _ => false

private def candidates (out : IO.FS.Handle) : IO Unit := do
  let signatures : List (List (Option String)) :=
    [[], [none], [some "tail"], [some "other"], [none, some "tail"], [some "tail", some "other"]]
  for ps in signatures do
    let sig := String.intercalate "," (ps.map fun p => p.getD "*")
    for head in [["__either__"], ["lib", "__either__"], ["__if_then_else__"]] do
      for test in [20, 21, 22, 24] do
        for a in [20, 21, 22, 23, 24] do
          for b in [20, 21, 22, 23, 24] do
            let x := Input.leaf test
            let y := Input.leaf a
            let z := Input.leaf b
            for n in [0, 2, 3, 4] do
              for vs in [[x,y,z], [pack x [y,z]], [.wrap (.pair x (.wrap (.pair y z)))]] do
                let call := List.replicate n Arg.ty ++ vs.map Arg.value
                let answer := match continuation unqualified ready ps head call with
                  | none => "-"
                  | some (p,l,r) => s!"{p} {encode l} {encode r}"
                let values := String.intercalate " " (call.map encodeArg)
                out.putStrLn s!"tail ({sig}) {String.intercalate "." head} {call.length} {values} {answer}"

private def scopes (out : IO.FS.Handle) : IO Unit := do
  let paths : List (String × Walk) :=
    [("tail", .read "tail"), ("other", .read "other"), ("lib.tail", .skip)]
  let variants := paths.flatMap fun (x,t) =>
    [(x,t), ("(tail):" ++ x, .mask ["tail"] t),
     ("(*,other):" ++ x, .mask ["other"] t),
     ("(other,*,tail):" ++ x, .mask ["other", "tail"] t),
     ("let:" ++ x, .both t (.mask ["tail"] (.read "tail"))),
     ("callee:" ++ x, .both t .skip), ("arg:" ++ x, .both .skip t)]
  for name in ["tail", "other"] do
    for (a,x) in variants do
      for (b,y) in variants do
        for (c,z) in paths do
          let pair := Walk.both x y
          let body := Walk.both (.inner 1 name pair) z
          out.putStrLn s!"scope {name} {a} {b} {c} {freeName "tail" body} {freeName name pair}"

def main (args : List String) : IO Unit := do
  let [path] := args | throw (IO.userError "expected output file")
  IO.FS.withFile path .write fun out => do
    let calls := ((List.range 8).flatMap sequences) ++ (List.range 5).flatMap fun n =>
      packets.map fun p => List.replicate n .ty ++ [.value p]
    for (name, types, arity) in shapes do
      for call in calls do
        let result := if arity = 0 then none else classify types (arity - 1) call
        let answer := match result with
          | none => "-"
          | some (n, ps) => s!"{n} {String.intercalate " " (ps.map encode)}"
        out.putStrLn s!"{name} {types} {arity} {call.length} {String.intercalate " " (call.map encodeArg)} {answer}"
    candidates out
    scopes out
