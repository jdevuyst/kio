import KioSurface.Splice
import KioSurface.Blocks

open Kio.Surface.Splice

#print axioms Kio.Surface.Blocks.lossless
#print axioms Kio.Surface.Blocks.independent
#print axioms Kio.Surface.Blocks.trailing
#print axioms Kio.Surface.Blocks.empty
#print axioms Kio.Surface.Blocks.bindingLast
#print axioms Kio.Surface.Blocks.denyAction
#print axioms Kio.Surface.Blocks.order
#print axioms Kio.Surface.Blocks.correct
#print axioms forward
#print axioms reverse
#print axioms positions
#print axioms missing
#print axioms empty
#print axioms only
#print axioms outside
#print axioms finalPacket
#print axioms separate

private def forms : List (Form × String) :=
  [(.forward, ".>"), (.forwardLast, ".>>"), (.reverse, ".<"), (.reverseFirst, ".<<")]

private def apply (f : Form) (op target : String) :=
  if front f then "r" ++ op ++ target else target ++ op ++ "r"

private def render (args : List (Option String)) :=
  String.intercalate "," (args.map (·.getD "r"))

def main (argv : List String) : IO Unit := do
  let [table, folder] := argv | throw (IO.userError "expected table and example directory")
  let dir : System.FilePath := folder
  IO.FS.createDirAll dir
  IO.FS.withFile table .write fun rows => do
    for (f, token) in forms do
      for width in [:129] do
        let args := List.range width
        let groups := if width == 0 then [] else [args]
        let some [result] := splice f groups | throw (IO.userError "lost the selected group")
        let row := String.intercalate " " (result.map fun arg => toString (arg.getD width))
        rows.putStrLn s!"{token} {front f} {width} {row}"
  IO.FS.withFile (dir / "arms") .write fun good => do
    IO.FS.withFile (dir / "reject") .write fun bad => do
      for ((f, op), i) in forms.zipIdx do
        let some [pair] := splice f [["a"]] | throw (IO.userError "bad pair")
        let some joined := attach [pair] ["b"] | throw (IO.userError "missing blocks")
        let some [different] := splice f [["a","b"]] | throw (IO.userError "bad triple")
        let args := render pair
        good.putStrLn s!"simple{i}|{apply f op "pair[A](a)"}|({args})"
        good.putStrLn s!"triple{i}|{apply f op "triple(a,b)"}|({render different})"
        good.putStrLn s!"block{i}|{apply f op "joined (a) { b }"}|(({render joined.packet}),b)"
        good.putStrLn s!"bare{i}|{apply f op "joined { a }"}|(r,a)"
        good.putStrLn s!"alone{i}|{apply f op "keep[A]"}|r"
        if front f then
          good.putStrLn s!"staged{i}|{apply f op "before(a)"}(b)|({args},b)"
        else
          good.putStrLn s!"staged{i}|{apply f op "after(b)(a)"}|(b,{args})"
          good.putStrLn s!"types{i}|{apply f op "family(b)[A]"}|r"
          good.putStrLn s!"chained{i}|{apply f op "(a.>later)"}|a"
        bad.putStrLn (apply f op "keep()")
        bad.putStrLn (apply f op "joined () { a }")
