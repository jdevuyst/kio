import KioSurface.BackendSpelling

open Kio.Backend.Spelling

#print axioms undoRest
#print axioms inverse
#print axioms injective
#print axioms separated
#print axioms path
#print axioms member
#print axioms modules

namespace SpellingExamples

def words : Nat → List (List Nat)
  | 0 => [[]]
  | n+1 => (words n).flatMap fun tail => [97, 122, 65, 48, 95, 47].map (· :: tail)

def text (xs : List Nat) := String.ofList (xs.map Char.ofNat)
def showName (input : Option (List Nat)) := (input.map text).getD "!"

-- The leading K of KioModule_ is the tag in moduleKey.
def framed (xs : List Nat) :=
  "ioModule_".toList.map Char.toNat ++ xs.flatMap fun
    | 95 => [95, 117]
    | 47 => [95, 115]
    | x => [x]

def write (stream : IO.FS.Handle) (xs : List Nat) : IO Unit := do
  let value := showName (render false xs)
  let typeName := showName (render true xs)
  let path := xs.splitOn 47
  let cased := segments path
  let joined := showName (cased.map ([47].intercalate ·))
  let key := showName (cased.map (moduleKey framed path))
  stream.putStrLn s!"{text xs} {value} {typeName} {joined} {key}"

end SpellingExamples

open SpellingExamples

def main (args : List String) : IO Unit := do
  let [file] := args | throw (IO.userError "expected spelling table")
  IO.FS.withFile file .write fun stream => do
    for length in [:7] do
      for name in words length do write stream name
    for i in [:26] do
      write stream [95, 65+i, 57, 95, 97+i, 122, 48, 95, 95]
      write stream [97+i, 95, 97+i, 47, 95, 97+i, 95]
