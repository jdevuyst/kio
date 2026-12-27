import KioPrime.Types

namespace Kio.Prime.Source

private def stars : Kind → String
  | .star => ""
  | .constructor k => "*" ++ stars k

def bracket (name : String) (k : Kind) := "[" ++ stars k ++ name ++ "]"

/-- The generated binder has more characters than every enclosing name. -/
def freshType (scope : List String) : String :=
  "A" ++ String.ofList (List.replicate (scope.foldl (fun n (s : String) => max n s.length) 0) 'a')

def typeIn (scope : List String) : Ty → String
  | .unit => "."
  | .bottom => "!"
  | .bound i => scope[i]!
  | .atom _ => panic! "expected a type with lexical binders in these source examples"
  | .all k body =>
    let name := freshType scope
    bracket name k ++ " " ++ typeIn (name :: scope) body
  | .binary op l r =>
    -- A leading quantifier would otherwise extend over the right operand.
    let lhs := match l with
      | .all .. => "(" ++ typeIn scope l ++ ")"
      | _ => typeIn scope l
    let rhs := typeIn scope r
    match op with
    | .apply => lhs ++ "[" ++ rhs ++ "]"
    | .product => "(" ++ lhs ++ " & " ++ rhs ++ ")"
    | .sum => "(" ++ lhs ++ " | " ++ rhs ++ ")"
    | .arrow => "(" ++ lhs ++ " -> " ++ rhs ++ ")"

end Kio.Prime.Source
