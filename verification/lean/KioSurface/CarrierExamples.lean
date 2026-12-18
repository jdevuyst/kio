import KioSurface.BackendCarrier

open Kio.Backend.Carrier

#print axioms combine
#print axioms minimum
#print axioms independent
#print axioms compositional
#print axioms apply_stage
#print axioms residual
#print axioms Kio.Backend.Carrier.identity
#print axioms stage_restore
#print axioms safe
#print axioms same_dep
#print axioms one
#print axioms stable
#print axioms specialize
#print axioms visible
#print axioms outside_pack
#print axioms outside_many

namespace CarrierExamples

def symbol : Op → String
  | .prod => "p"
  | .sum => "s"
  | .fn => "f"
  | .app => "a"

def code : Ty → String
  | .outside i => toString i
  | .bound i => "b" ++ toString i
  | .node op a b => symbol op ++ code a ++ code b
  | .quant i t => "q" ++ toString i ++ code t

/-- The only nominal in the comparison takes three ordinary type arguments. -/
def arity : Ty → Nat
  | .outside 3 => 3
  | .node .app a _ => arity a - 1
  | _ => 0

def kind (t : Ty) : String :=
  String.join (List.replicate (arity t) ">*") ++ "*"

/-- Count holes from the left. Binders, including ambient capture slots,
    are addressed from the right in the current scope. -/
def key (root : String) : Shape → Nat → Nat → String × Nat
  | .hole, d, left => (s!"b{left - 1 + d};", left - 1)
  | .bound i, d, left => (s!"b{d - 1 - i};", left)
  | .node op a b, d, left =>
    let (x, next) := key root a d left
    let (y, rest) := key root b d next
    ((if op = .app then "a1;" else symbol op) ++ x ++ y, rest)
  | .quant _ t, d, left =>
    let (body, rest) := key root t (d + 1) left
    ("q" ++ (if d = 0 then root else "*") ++ body, rest)

def terms (d : Nat) : List Ty :=
  let xs := [.outside 0, .outside 1, .outside 2] ++ (List.range d).map Ty.bound
  let app := xs.flatMap fun x => xs.flatMap fun y => xs.map fun z =>
    Ty.node .app (.node .app (.node .app (.outside 3) x) y) z
  xs ++ app ++ xs.flatMap fun x => xs.flatMap fun y =>
    [Op.prod, .sum, .fn].map fun op => .node op x y

def emit (h : IO.FS.Handle) (t : Ty) (arity : Nat := 0) : IO Unit := do
  let plan := stage 0 t
  let n := plan.fields.length
  let root := String.join (List.replicate arity ">*") ++ "*"
  let (body, 0) := key root plan.shape 0 n | throw (IO.userError "unconsumed captures")
  let kinds := String.join (plan.fields.map kind)
  let slots := String.intercalate "," (plan.fields.map code)
  h.putStrLn s!"{arity} {code (.quant 0 t)} e{n};{kinds}{body} [{slots}]"

end CarrierExamples

open CarrierExamples

def main (args : List String) : IO Unit := do
  let [path] := args | throw (IO.userError "expected carrier table path")
  IO.FS.withFile path .write fun h => do
    for a in terms 1 do
      emit h a
      for b in terms 1 do
        emit h (.node .fn a b)
    for b in terms 2 do
      emit h (.quant 1 b)
      emit h (.node .prod (.quant 1 b) (.bound 0))
    for c in terms 3 do
      emit h (.quant 1 (.quant 2 c))

    -- F is itself a ternary type constructor. The final argument can
    -- refer to a variable introduced after F.
    for nested in [false, true] do
      let xs := [.outside 0, .outside 1, .outside 2] ++
        (if nested then [Ty.bound 1] else [])
      for x in xs do
        for y in xs do
          for z in xs do
            let t := Ty.node .app (.node .app (.node .app (.bound 0) x) y) z
            emit h (if nested then .quant 1 t else t) 3
