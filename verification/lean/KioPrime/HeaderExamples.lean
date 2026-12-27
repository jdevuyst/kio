import KioPrime.Header

open Kio.Prime.Header

#print axioms intersects
#print axioms exposure
#print axioms admission
#print axioms member
#print axioms imported
#print axioms keep
#print axioms selected
#print axioms observations
#print axioms sameHost
#print axioms aliases
#print axioms shadow

namespace HeaderExamples

def paths : List Path := [[0], [0, 0], [0, 0, 0], [0, 1], [1], [1, 0], [1, 1]]
def masks := [Visibility.all, .hidden] ++ paths.map Visibility.only
def encode (p : Path) := String.join (p.map toString)
def vis : Visibility → String
  | .all => "*"
  | .hidden => "-"
  | .only p => encode p

def provider (name : String) (grow : Bool) :=
  s!"mod {name};\npub host type T;\npub host fn id(x: T) -> T;\n" ++
    "pub host fn other(x: T) -> T;\n" ++
    (if grow then "pub fn use_it() { () }\npub fn x() { () }\n" else "")

def extras : List (String × Header) :=
  [("", []),
   ("import n { fn id as use_it }", [(1, .item [1] 0)]),
   ("import m { fn id as use_it }", [(1, .item [0] 0)]),
   ("import m as use_it;", [(1, .qualifier [0])]),
   ("import n as q;", [(2, .qualifier [1])]),
   ("import n { fn id as x }", [(3, .item [1] 0)]),
   ("import n { type T as U }", [(4, .item [1] 1)]),
   ("import n { fn id as call }", [(5, .item [1] 0)])]

def fixed : Header := [(0, .item [0] 1), (1, .item [0] 0), (2, .qualifier [0]), (5, .localItem 0)]

def cases (root : System.FilePath) : IO Unit := do
  let original := "import m { type T; fn id as use_it }\nimport m as q;\n"
  for i in [:extras.length] do
    let some (line, fields) := extras[i]? | throw (IO.userError "missing header")
    for (body, code, witness) in [("unused", "x", "x"),
        ("selected", "use_it(x)", "q.id(x)"), ("qualified", "q.id(x)", "use_it(x)")] do
      for grow in [false, true] do
        for front in [false, true] do
          let dir := root / s!"header-{i}-{body}-{grow}-{front}"
          IO.FS.createDirAll (dir / "src")
          let more := line ++ "\n"
          let imports := if front then more ++ original else original ++ more
          let header := if front then fields ++ fixed else fixed ++ fields
          IO.FS.writeFile (dir / "src" / "m.kio") (provider "m" grow)
          IO.FS.writeFile (dir / "src" / "n.kio") (provider "n" grow)
          IO.FS.writeFile (dir / "src" / "client.kio") ("mod client;\n" ++ imports ++
            "pub fn call(x: T) -> T { " ++ code ++ " }\n")
          if admit header then IO.FS.writeFile (dir / "expected.equiv") (
            "equiv same(x: T) { call(x); " ++ witness ++ " }\n")
          IO.FS.writeFile (dir / "demo.pkg.kio") "pkg demo;\nbuild { cache (); }\n"
          IO.FS.writeFile (dir / "expected.exit") (if admit header then "0\n" else "13\n")
          if !admit header then IO.FS.writeFile (dir / "expected.diagnostic") "binding `"

end HeaderExamples

open HeaderExamples

def main (args : List String) : IO Unit := do
  let [table, root] := args | throw (IO.userError "expected visibility and package paths")
  IO.FS.withFile table .write fun stream => do
    for p in paths do
      for q in paths do
        for a in masks do
          for b in masks do
            stream.putStrLn s!"{encode p} {encode q} {vis a} {vis b} {visible p a} {vis (intersection a b)} {covers p q a b}"
  cases root
