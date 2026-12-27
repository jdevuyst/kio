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

example : needsReload [0] [0, 1] (fun _ => "USD") (fun _ => some "USD") true := rfl
example : needsReload [0] [0] (fun _ => "USD") (fun _ => some "EUR") true := rfl
example : needsReload [0] [0] (fun _ => "") (fun _ => none) true := rfl

example : needsReload [0] [0] (fun _ => "USD") (fun _ => some "USD") false := rfl
example : needsReload [0] [0] (fun _ => "USD") (fun _ => some "USD") true = false := rfl

#print axioms Kio.Repl.unchanged
#print axioms Kio.Repl.closure
#print axioms Kio.Repl.least
#print axioms Kio.Repl.prerequisite
#print axioms Kio.Repl.cycle
#print axioms Kio.Repl.removal_closed
#print axioms Kio.Repl.removal_maximal
#print axioms Kio.Repl.bound_projections
#print axioms Kio.Repl.initializer_once
#print axioms Kio.Repl.unaffected
#print axioms Kio.Repl.recovery
#print axioms Kio.Repl.visit_isolated
example : afterSave (fun _ => [[0, 1], [2]]) (fun m n => m == 1 && n == 1) 1 = [[2]] := rfl
example : afterSave (fun _ => [[0, 1], [2]]) (fun m n => m == 1 && n == 1) 0 = [[0, 1], [2]] := rfl
example : reviseDraft (fun _ => [[1]]) 0 [[2]] 1 = [[1]] := rfl

#print axioms Kio.Repl.local_revision
#print axioms Kio.Repl.saved_priority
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
