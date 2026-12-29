import KioSurface.Implementation
import KioSurface.MacroReuse
import KioSurface.Schedule
import KioPrime.Render

open Kio.Prime Kio.Surface Kio.Prime.Examples Kio.Surface.Implementation

namespace MacroCases

private def unary := Ty.binary .arrow .unit .unit
private def tuple := Ty.binary .product .unit .unit
private def invoke := Program.give .invoke
private def anchor (t : Ty) := Program.relate (.fixed t)
private def inspect := Program.inspect (.give .unit) invoke
private def literal := Body.explicit .unit
private def identity := Body.lambda (.explicit (.var 0))
-- Index 0 is the callback's Unit parameter; index 1 is the outer action.
private def effect := Body.explicit (.app (.var 1) .unit)

/-- The order gives the de Bruijn slots. Names are used only to render the
    concrete source and to assemble the example terms. -/
private def bindings : List (String × Val) := [
  ("ct", .proof), ("fills", .context []), ("target", .type (.candidate .target)),
  ("callback", .callback), ("__type_unit__", .primitive .typeUnit),
  ("__type_arrow__", .primitive .typeArrow), ("__fill_result__", .primitive .fillResult),
  ("__term_type__", .primitive .termType), ("__term_unit__", .primitive .termUnit),
  ("__term_call__", .primitive .termCall), ("__type_view__", .primitive .typeView)]

private def implementationNames := bindings.map Prod.fst
private def implementationEnv := bindings.map Prod.snd
private def ref (locals : List String) (s : String) : Term := .var ((locals ++ implementationNames).idxOf s)
private def packet : List Term → Term
  | [] => .unit
  | [a] => a
  | a :: as => .pair a (packet as)
private def call (locals : List String) (op : String) (args : List Term) : Term :=
  .app (ref locals op) (packet (ref locals "ct" :: args))

/-- Computing either fill executes the same append, but the pair can select
    its parent. The optional target view occurs in a discarded let binding. -/
private def implementation (arrow child inspect : Bool) : Term :=
  let u := call [] "__type_unit__" []
  let typ := if arrow then call [] "__type_arrow__" [u, u] else u
  let extend := call [] "__fill_result__" [ref [] "fills", typ]
  let result := fun locals =>
    let cb := ref locals "callback"
    let invoke := call locals "__term_call__" [call locals "__term_type__" [cb], cb,
                                              call locals "__term_unit__" []]
    Term.pair invoke (ref locals (if child then "descendant" else "fills"))
  let extended := ["descendant"]
  .letE extend (if inspect then
    .letE (call extended "__type_view__" [ref extended "target"]) (result ("view" :: extended))
    else result extended)

inductive Plan where
  | supplied (p : Program)
  | body (core : Term)

instance : Coe Program Plan := ⟨Plan.supplied⟩

structure Sample where
  name : String
  header : Option Ty
  callback : Body
  plan : Plan
  expected : Nat

def samples : List Sample := [
  ⟨"anchored-identity", none, identity, .body (implementation true true false), 0⟩,
  ⟨"discarded-identity-fill", none, identity, .body (implementation true false false), 14⟩,
  ⟨"unanchored-identity", none, identity, invoke, 14⟩,
  ⟨"strict-observation", none, identity, .body (implementation true true true), 15⟩,
  ⟨"synthesized-observation", none, literal, .body (implementation false true true), 0⟩,
  ⟨"known-observation", some .unit, literal, .body (implementation false true true), 0⟩,
  ⟨"context-observation", some .unit, literal, Program.inspect invoke invoke, 0⟩,
  ⟨"unit-selects-constant", some .unit, effect, inspect, 0⟩,
  ⟨"arrow-selects-call", some unary, identity, inspect, 0⟩,
  ⟨"ignored-bad-callback", none, identity, anchor .unit (.give .unit), 14⟩,
  ⟨"wrong-recipe", none, identity, anchor unary (.give .unit), 15⟩,
  ⟨"self-then-ground", none, effect, Program.relate .target (anchor .unit invoke), 0⟩,
  ⟨"ground-then-self", none, effect, anchor .unit (.relate .target invoke), 0⟩,
  ⟨"conflict-forward", none, literal, anchor .unit (anchor unary invoke), 14⟩,
  ⟨"conflict-reverse", none, literal, anchor unary (anchor .unit invoke), 14⟩,
  ⟨"synthesized", none, literal, invoke, 0⟩,
  ⟨"discard-callback", none, effect, anchor .unit (.give .unit), 0⟩,
  ⟨"build-pair", none, .explicit (.pair .unit .unit),
    anchor tuple (.give (.pair .unit .unit)), 0⟩
]

private def Plan.program : Plan → Option Program
  | .supplied p => some p
  | .body core => do
    let (.pair (.quote r) (.context cs), need) ← analyze implementationEnv core | none
    return toProgram r cs need

def run (s : Sample) : Nat × String :=
  match s.plan.program with
  | none => (1, "implementation outside the supported fragment")
  | some p =>
    let header := s.header.orElse fun _ => s.callback.independentResult (fun _ => none) [] [unary]
    match elaborate (fun _ => none) [] [unary] header s.callback p with
    | .error .typing => (14, "")
    | .error .observation | .error .invalidResult => (15, "")
    | .ok (term, _) => (0, termText ["action"] term)

example : samples.all (fun s => (run s).1 == s.expected) = true := by decide

end MacroCases

#print axioms Kio.Surface.Implementation.evaluates_iff
#print axioms Kio.Surface.Implementation.discarded_observation
#print axioms Kio.Surface.Implementation.returned_pair
#print axioms Kio.Surface.Implementation.select_context
#print axioms Kio.Surface.execute_characterization
#print axioms Kio.Surface.read_after_relations
#print axioms Kio.Surface.adopt_iff
#print axioms Kio.Surface.Body.independentResult_iff
#print axioms Kio.Surface.elaborate_sound
#print axioms Kio.Surface.opposite_open_action_orders
#print axioms Kio.Surface.known_shared_action_orders
#print axioms Kio.Surface.Reuse.guarded
#print axioms Kio.Surface.Reuse.replay
#print axioms Kio.Surface.Reuse.call
#print axioms Kio.Surface.Reuse.reuse
#print axioms Kio.Surface.Reuse.caller_replay
#print axioms Kio.Surface.Schedule.keep
#print axioms Kio.Surface.Schedule.release
#print axioms Kio.Surface.Schedule.complete
#print axioms Kio.Surface.Schedule.same_prefix

def main (args : List String) : IO Unit := do
  let [output] := args | throw (IO.userError "expected sample table path")
  IO.FS.writeFile output (String.join (MacroCases.samples.map fun s =>
    let (status, term) := MacroCases.run s
    let body := match s.plan with
      | .supplied _ => ""
      | .body core => "\t" ++ blockText MacroCases.implementationNames core
    s!"{s.name}\t{status}\t{term}{body}\n"))
