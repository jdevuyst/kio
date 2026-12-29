import KioPrime.Types

namespace Kio.Prime.Source

private def stars : Kind → String
  | .star => ""
  | .constructor k => "*" ++ stars k

def bracket (name : String) (k : Kind) := "[" ++ stars k ++ name ++ "]"

/-- The generated binder has more characters than every enclosing name. -/
def freshType (scope : List String) : String :=
  "A" ++ String.ofList (List.replicate (scope.foldl (fun n (s : String) => max n s.length) 0) 'a')

private def groupForall (ty : Ty) (text : String) : String :=
  match ty with
  | .all .. => "(" ++ text ++ ")"
  | _ => text

def typeIn (scope : List String) : Ty → String
  | .unit => "."
  | .bottom => "!"
  | .bound i => scope[i]!
  | .atom _ => panic! "expected a type with lexical binders in these source examples"
  | .all k body =>
    let name := freshType scope
    bracket name k ++ " " ++ typeIn (name :: scope) body
  | .binary op l r =>
    let lhs := groupForall l (typeIn scope l)
    let rhs := typeIn scope r
    match op with
    | .apply => lhs ++ "[" ++ rhs ++ "]"
    | .product => "(" ++ lhs ++ " & " ++ groupForall r rhs ++ ")"
    | .sum => "(" ++ lhs ++ " | " ++ groupForall r rhs ++ ")"
    | .arrow => "(" ++ lhs ++ " -> " ++ rhs ++ ")"

end Kio.Prime.Source
