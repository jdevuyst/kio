import KioSurface.Repl

open Kio.Prime Kio.Repl

-- The next strict redex exposes the call. There is no host answer in
-- the REPL, so the application itself is the residual.
example : Inspect (.letE .unit (.app (.var 1) (.var 0))) (.app (.var 0) .unit) := by
  apply Inspect.localStep (Step.bind ⟨_, Form.unit⟩)
  exact .finish ⟨_, .apply .external .unit⟩

-- A surrounding identity can reduce even when its argument is opaque.
example : Inspect (.app (.lam .unit (.var 0)) (.app (.var 0) .unit)) (.app (.var 0) .unit) := by
  apply Inspect.localStep (Step.beta ⟨_, .apply .external .unit⟩)
  exact .finish ⟨_, .apply .external .unit⟩

example : needsReload [0] [0, 1] (fun _ => "USD") (fun _ => some "USD") := rfl
example : needsReload [0] [0] (fun _ => "USD") (fun _ => some "EUR") := rfl
example : needsReload [0] [0] (fun _ => "") (fun _ => none) := rfl

#print axioms Kio.Repl.unchanged
#print axioms Kio.Repl.closure
#print axioms Kio.Repl.least
#print axioms Kio.Repl.prerequisite
#print axioms Kio.Repl.cycle
#print axioms Kio.Repl.removal_closed
#print axioms Kio.Repl.removal_maximal
#print axioms Kio.Repl.unaffected
#print axioms Kio.Repl.recovery
#print axioms Kio.Repl.visit_isolated
#print axioms Kio.Repl.add
#print axioms Kio.Repl.unload
#print axioms Kio.Repl.safe_unload
#print axioms Kio.Repl.failure
#print axioms Kio.Repl.insert_fresh
#print axioms Kio.Repl.same_bindings
#print axioms Kio.Repl.same_references
#print axioms Kio.Repl.query_type
#print axioms Kio.Repl.purity
#print axioms Kio.Repl.preserves
#print axioms Kio.Repl.terminates
#print axioms Kio.Repl.inspect_query
#print axioms Kio.Repl.opaque_call

def main : IO Unit := pure ()
