import KioPrime.Typing
import KioPrime.Source

namespace Kio.Prime.Examples


/-- Function and lambda bodies can contain scalar lets. A let in one of
    these examples always occurs in a legal statement position. -/
private def render (scope names : List String) : Term → (block : Bool) → String
  | .unit, _ => "()"
  | .var i, _ => names[i]!
  | .tapp f t, _ => "(" ++ render scope names f false ++ ")[" ++ Source.typeIn scope t ++ "]"
  | .app f x, _ => "(" ++ render scope names f false ++ ")(" ++ render scope names x false ++ ")"
  | .pair l r, _ => "(" ++ render scope names l false ++ ", " ++ render scope names r false ++ ")"
  | .lam t b, _ =>
    let n := "v" ++ toString names.length
    ".(" ++ n ++ ": " ++ Source.typeIn scope t ++ ") { " ++ render scope (n :: names) b true ++ " }"
  | .tlam k b, _ =>
    let n := Source.freshType scope
    "." ++ Source.bracket n k ++ " { " ++ render (n :: scope) names b true ++ " }"
  | .letE rhs tail, true =>
    let n := "v" ++ toString names.length
    "let " ++ n ++ " = " ++ render scope names rhs false ++ "; " ++ render scope (n :: names) tail true
  | _, _ => panic! "term outside the source examples"

def termText (names : List String) (t : Term) := render [] names t false
def blockText (names : List String) (t : Term) (scope : List String := []) := render scope names t true

end Kio.Prime.Examples
