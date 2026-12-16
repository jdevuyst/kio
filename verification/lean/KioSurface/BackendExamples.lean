import KioSurface.Backend
import KioSurface.BackendTyped
import KioSurface.BackendDispatch

open Kio.Backend

#print axioms staged
#print axioms call_order
#print axioms prepare_correct
#print axioms either_order
#print axioms chain
#print axioms selected
#print axioms reservation
#print axioms history
#print axioms roundtrip
#print axioms dispatch_payload
#print axioms walk_decode
#print axioms cases_original
#print axioms switch_original
#print axioms fused_call
#print axioms keep_left
#print axioms callback
#print axioms Typed.agreement
#print axioms Typed.pick_payload
#print axioms retained
#print axioms observation
#print axioms return_guard
#print axioms cleanup
#print axioms unwind
#print axioms nested_unwind
#print axioms reentry
#print axioms preservation

def main : IO Unit := pure ()
